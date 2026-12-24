//! `statusrail configure`: serves a one-page layout editor on the loopback interface and writes what the page saves
//! to the config file.
//!
//! This server can rewrite the user's config, which may hold shell commands the status line runs. Every request
//! therefore has to prove it comes from the page this process opened: the `Host` header must name the loopback
//! address, and API calls must carry the random token from the page URL. Both checks live in [`api::respond`].

mod api;

use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use api::{Request, Response, Site};

use crate::cli;
use crate::env::Env;

const USAGE: &str = "usage: statusrail configure [--port N] [--no-open]";

/// The server exits when no request arrives for this long, so a forgotten tab does not leave it running.
const IDLE_LIMIT: Duration = Duration::from_mins(15);
const ACCEPT_POLL: Duration = Duration::from_millis(20);
/// One request, from first byte to last, must arrive within this time.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 256 * 1024;
const MAX_DISCARD: usize = 4 * 1024 * 1024;
/// How long a refused client gets to finish sending and close.
const LINGER: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq, Eq)]
struct Options {
    /// 0 lets the OS pick a free port.
    port: u16,
    open_browser: bool,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        port: 0,
        open_browser: true,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-open" => options.open_browser = false,
            "--port" => {
                options.port = args
                    .next()
                    .and_then(|port| port.parse().ok())
                    .ok_or("--port needs a number from 0 to 65535")?;
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(options)
}

/// 32 hex characters nobody outside this process can guess.
fn random_token() -> String {
    let mut bytes = [0_u8; 16];
    let from_os = File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes));
    if from_os.is_ok() {
        return format!("{:032x}", u128::from_be_bytes(bytes));
    }
    // shortcut: without /dev/urandom (Windows) the secret is std's per-process SipHash key, which is seeded from the
    // OS; switch to a real CSPRNG call when Windows becomes a supported target.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let word = |salt: u8| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u8(salt);
        hasher.write_u128(nanos);
        hasher.write_u32(std::process::id());
        hasher.finish()
    };
    format!("{:016x}{:016x}", word(0), word(1))
}

fn open_in_browser(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(opener);
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Waited on from its own thread: some `xdg-open` handlers stay in the foreground until the browser exits.
    thread::spawn(move || {
        if !command.status().is_ok_and(|status| status.success()) {
            cli::err("statusrail configure: could not open a browser; open the URL above yourself");
        }
    });
}

/// Appends what one `read` returns to `buffer`. The whole request shares `deadline`, so a client that trickles
/// bytes cannot hold this single-threaded server.
fn read_some(stream: &mut TcpStream, buffer: &mut Vec<u8>, deadline: Instant) -> io::Result<usize> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    stream.set_read_timeout(Some(remaining))?;
    let mut chunk = [0_u8; 8192];
    let count = stream.read(&mut chunk)?;
    buffer.extend_from_slice(chunk.get(..count).unwrap_or_default());
    Ok(count)
}

/// Reads and drops what a refused client is still sending (an oversized body, say) until it closes. Closing a
/// socket with unread input resets the connection, which can destroy the response before the client reads it.
fn discard_until_closed(stream: &mut TcpStream) {
    let deadline = Instant::now() + LINGER;
    let mut dropped = 0;
    let mut scratch = Vec::new();
    while dropped < MAX_DISCARD {
        scratch.clear();
        match read_some(stream, &mut scratch, deadline) {
            Ok(count) if count > 0 => dropped += count,
            _ => return,
        }
    }
}

/// Reads one request. `Err` is the response for a request that cannot be served as sent.
fn read_request(stream: &mut TcpStream) -> Result<Request, Response> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let late = |_: io::Error| Response::error(408, "the request did not arrive in time");
    let malformed = || Response::error(400, "malformed request");
    let mut head = Vec::new();
    let head_end = loop {
        if let Some(position) = head.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
        if head.len() > MAX_HEAD {
            return Err(Response::error(431, "request head is too large"));
        }
        if read_some(stream, &mut head, deadline).map_err(late)? == 0 {
            return Err(malformed());
        }
    };
    let mut body = head.split_off(head_end);
    let mut request = std::str::from_utf8(&head)
        .ok()
        .and_then(Request::parse_head)
        .ok_or_else(malformed)?;
    let length = request.content_length().ok_or_else(malformed)?;
    if length > MAX_BODY {
        return Err(Response::error(413, "request body is larger than 256 KB"));
    }
    while body.len() < length {
        if read_some(stream, &mut body, deadline).map_err(late)? == 0 {
            return Err(malformed());
        }
    }
    body.truncate(length);
    request.body = body;
    Ok(request)
}

/// Serves one connection (one request; every response closes it). True when the page asked the server to quit.
fn serve_connection(mut stream: TcpStream, site: &Site) -> bool {
    // Accepted sockets inherit the listener's non-blocking mode on some platforms.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(REQUEST_TIMEOUT));
    let (response, refused_unread) = match read_request(&mut stream) {
        Ok(request) => (api::respond(site, &request), false),
        Err(response) => (response, true),
    };
    let _ = stream.write_all(&response.to_bytes());
    let _ = stream.shutdown(Shutdown::Write);
    if refused_unread {
        discard_until_closed(&mut stream);
    }
    response.quit
}

/// Serves requests one at a time until the page quits or `idle_limit` passes without a connection.
fn serve(listener: &TcpListener, site: &Site, idle_limit: Duration) -> io::Result<()> {
    // Non-blocking accept is what lets this loop notice the idle limit without a second thread.
    listener.set_nonblocking(true)?;
    let mut last_connection = Instant::now();
    while last_connection.elapsed() < idle_limit {
        match listener.accept() {
            Ok((stream, _)) => {
                if serve_connection(stream, site) {
                    return Ok(());
                }
                last_connection = Instant::now();
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub fn run(env: &Env, args: &[String]) -> ExitCode {
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(message) => {
            cli::err(&format!("statusrail configure: {message}\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    let bound = TcpListener::bind((Ipv4Addr::LOCALHOST, options.port))
        .and_then(|listener| Ok((listener.local_addr()?.port(), listener)));
    let (port, listener) = match bound {
        Ok(bound) => bound,
        Err(error) => {
            cli::err(&format!(
                "statusrail configure: cannot listen on 127.0.0.1:{}: {error}",
                options.port
            ));
            return ExitCode::FAILURE;
        }
    };
    let preview_cache_dir =
        std::env::temp_dir().join(format!("statusrail-preview-{}", random_token()));
    let site = Site::new(env, port, random_token(), preview_cache_dir);
    cli::out(&site.url());
    cli::err(
        "statusrail configure: serving the page above until you click Done there, press Ctrl-C here, or 15 minutes \
         pass without a request",
    );
    if options.open_browser {
        open_in_browser(&site.url());
    }
    let served = serve(&listener, &site, IDLE_LIMIT);
    let _ = fs::remove_dir_all(site.preview_cache_dir());
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            cli::err(&format!("statusrail configure: {error}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::config::Config;
    use crate::testing::Sandbox;

    const TOKEN: &str = "feedfacefeedfacefeedfacefeedface";

    struct Reply {
        status: u16,
        body: Value,
    }

    /// Sends raw bytes and reads until the server closes the connection.
    fn exchange(port: u16, raw: &[u8]) -> Reply {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(raw).unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        Reply {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            body: serde_json::from_str(body).unwrap_or(Value::Null),
        }
    }

    fn call(port: u16, method: &str, path: &str, body: &str) -> Reply {
        let raw = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Statusrail-Token: {TOKEN}\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        exchange(port, raw.as_bytes())
    }

    fn listen(sandbox: &Sandbox) -> (TcpListener, Site) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let site = Site::new(
            &sandbox.env,
            port,
            TOKEN.to_owned(),
            sandbox.dir.join("preview-cache"),
        );
        (listener, site)
    }

    #[test]
    fn page_flow_over_a_real_socket_from_state_to_saved_file() {
        let sandbox = Sandbox::new("configure-socket", &[]);
        let (listener, site) = listen(&sandbox);
        let port = listener.local_addr().unwrap().port();
        thread::scope(|scope| {
            let server = scope.spawn(|| serve(&listener, &site, Duration::from_secs(30)));

            let page = exchange(
                port,
                format!("GET /?t={TOKEN} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").as_bytes(),
            );
            assert_eq!(page.status, 200);

            let state = call(port, "GET", "/api/state", "");
            assert_eq!(state.status, 200);
            let mut config = state.body["config"].clone();
            config["lines"] = json!([["context", "model"], ["spend"]]);
            config["context"]["warn"] = json!("55%");
            let payload = json!({ "config": config }).to_string();

            let preview = call(port, "POST", "/api/preview", &payload);
            assert_eq!(preview.status, 200);
            assert_eq!(preview.body["ansi"].as_str().unwrap().lines().count(), 2);

            let saved = call(port, "POST", "/api/save", &payload);
            assert_eq!(saved.status, 200, "{}", saved.body);
            let written = Config::read(&sandbox.env.config_path).unwrap();
            assert_eq!(serde_json::to_value(&written).unwrap(), config);

            assert_eq!(call(port, "POST", "/api/quit", "").status, 200);
            server.join().unwrap().unwrap();
        });
    }

    #[test]
    fn oversized_and_malformed_requests_are_answered_not_dropped() {
        let sandbox = Sandbox::new("configure-limits", &[]);
        let (listener, site) = listen(&sandbox);
        let port = listener.local_addr().unwrap().port();
        thread::scope(|scope| {
            let server = scope.spawn(|| serve(&listener, &site, Duration::from_secs(30)));

            let padding = "x".repeat(MAX_BODY);
            let too_big = call(
                port,
                "POST",
                "/api/save",
                &format!(r#"{{"config":{{}},"pad":"{padding}"}}"#),
            );
            assert_eq!(too_big.status, 413);
            assert!(!sandbox.env.config_path.exists());

            assert_eq!(exchange(port, b"nonsense\r\n\r\n").status, 400);
            let long_header = format!(
                "GET / HTTP/1.1\r\nX-Pad: {}\r\n\r\n",
                "x".repeat(2 * MAX_HEAD)
            );
            assert_eq!(exchange(port, long_header.as_bytes()).status, 431);
            let unsized_body = format!(
                "POST /api/save HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: -1\r\n\r\n"
            );
            assert_eq!(exchange(port, unsized_body.as_bytes()).status, 400);

            // The server still answers after each refusal.
            assert_eq!(call(port, "POST", "/api/quit", "").status, 200);
            server.join().unwrap().unwrap();
        });
    }

    #[test]
    fn server_stops_by_itself_when_idle() {
        let sandbox = Sandbox::new("configure-idle", &[]);
        let (listener, site) = listen(&sandbox);
        let started = Instant::now();
        serve(&listener, &site, Duration::from_millis(60)).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    #[test]
    fn arguments() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parse_args(&args(&["--port", "4173", "--no-open"])),
            Ok(Options {
                port: 4173,
                open_browser: false
            })
        );
        assert_eq!(parse_args(&[]).map(|options| options.port), Ok(0));
        assert!(parse_args(&args(&["--port"])).is_err());
        assert!(parse_args(&args(&["--port", "70000"])).is_err());
        assert!(parse_args(&args(&["--verbose"])).is_err());
    }

    #[test]
    fn tokens_are_long_and_differ() {
        let (first, second) = (random_token(), random_token());
        assert_eq!(first.len(), 32);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }
}
