// SPDX-License-Identifier: GPL-3.0-or-later
//! The browser version's web server: only this computer, only this page.

use crate::ui::{ApiError, Session, asset, unlocked};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

pub fn start(port: u16, open_browser: bool) -> Result<()> {
    let wanted = port;
    let (listener, port) = replace_older(port)
        .map(|l| (l, port))
        .or_else(|| {
            (port..port + 20).find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok().map(|l| (l, p)))
        })
        .context("no free port for the interface")?;
    if port != wanted {
        println!(
            "Port {wanted} is taken, maybe by an older Projetista still open. A page open there does not show this one."
        );
    }
    let url = format!("http://127.0.0.1:{port}/");
    println!("Projetista is running at {url}");
    println!(
        "Keep this window open while you use it. Use the Quit button (or close this window) to stop."
    );
    if open_browser {
        let _ = webbrowser::open(&url);
    }
    let session = Session::new()?;
    let dir = session.st.dir.clone();
    let session = Arc::new(Mutex::new(session));
    let (quit_tx, quit_rx) = mpsc::channel::<()>();
    let shared = session.clone();
    // One thread per connection: the page's files are served at once, while
    // the tools themselves run one at a time (they share the session).
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (session, quit) = (shared.clone(), quit_tx.clone());
            thread::spawn(move || {
                if serve(stream, port, &session) {
                    let _ = quit.send(());
                }
            });
        }
    });
    let _ = quit_rx.recv();
    // The listener thread still holds the session: clean up its files here.
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// While developing, `cargo run` takes the place of the build it replaces.
/// Otherwise the old one keeps the port, and the page open there keeps showing
/// the old program. Releases answer no `REPLACE`: they may hold unsaved work.
const REPLACE: &str = "dev/replace";

fn replace_older(port: u16) -> Option<TcpListener> {
    let bind = || TcpListener::bind(("127.0.0.1", port)).ok();
    if !cfg!(debug_assertions) {
        return None;
    }
    if let Some(free) = bind() {
        return Some(free);
    }
    ureq::post(&format!("http://127.0.0.1:{port}/api/{REPLACE}"))
        .timeout(Duration::from_secs(2))
        .send_string("{}")
        .ok()?;
    (0..40).find_map(|_| {
        thread::sleep(Duration::from_millis(50));
        bind()
    })
}

/// Answers one HTTP request, then closes the connection. Returns true when
/// the page asked to quit.
fn serve(stream: TcpStream, port: u16, session: &Mutex<Session>) -> bool {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (mut len, mut host, mut origin) = (0usize, String::new(), None::<String>);
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 {
            return false;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                len = v.parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("host") {
                host = v.to_ascii_lowercase();
            } else if k.eq_ignore_ascii_case("origin") {
                origin = Some(v.to_ascii_lowercase());
            }
        }
    }
    // Only this page may use the server: other web sites (directly, or by
    // pointing their own domain at 127.0.0.1) are turned away.
    let ours = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let trusted = ours.contains(&host)
        && origin.is_none_or(|o| ours.iter().any(|h| o == format!("http://{h}")));
    let path = target.split('?').next().unwrap_or("");
    let mut quit = false;
    let (status, ct, body): (u16, &str, Cow<[u8]>) = if !trusted {
        (403, "text/plain", Cow::Borrowed(b"forbidden"))
    } else if let Some(route) = path.strip_prefix("/api/") {
        let mut buf = vec![0; len];
        let parsed = reader
            .read_exact(&mut buf)
            .map_err(|e| e.to_string())
            .and_then(|_| {
                serde_json::from_slice::<Value>(if buf.is_empty() { b"{}" } else { &buf })
                    .map_err(|e| e.to_string())
            });
        let r = match parsed {
            // Without the session, which a long search may be holding.
            Ok(_) if cfg!(debug_assertions) && route == REPLACE => {
                quit = true;
                Ok(json!({"ok": true}))
            }
            Ok(v) => match unlocked(route, &v) {
                Some(out) => out,
                None => {
                    let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
                    let r = s.call(route, v);
                    quit = s.quit_requested();
                    r
                }
            },
            Err(e) => Err(ApiError {
                error: e,
                code: None,
            }),
        };
        let (status, v) = match r {
            Ok(v) => (200, v),
            Err(e) => (400, json!(e)),
        };
        let body = Cow::Owned(v.to_string().into_bytes());
        (status, "application/json; charset=utf-8", body)
    } else if let Some((bytes, ct)) = asset(path).filter(|_| matches!(method, "GET" | "HEAD")) {
        (200, ct, bytes)
    } else {
        (404, "text/plain", Cow::Borrowed(b"not found"))
    };
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        _ => "Not Found",
    };
    let mut out = &stream;
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = out.write_all(head.as_bytes());
    if method != "HEAD" {
        let _ = out.write_all(&body);
    }
    let _ = out.flush();
    let _ = stream.shutdown(Shutdown::Write);
    quit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends one raw request to `serve` and returns the status line and body.
    fn http(request: &str) -> (String, String) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = Arc::new(Mutex::new(Session::new().unwrap()));
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve(stream, port, &session);
        });
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(request.replace("PORT", &port.to_string()).as_bytes())
            .unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).unwrap();
        server.join().unwrap();
        let (head, body) = out.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_string(), body.to_string())
    }

    #[test]
    fn server_answers_only_its_own_page() {
        let (st, body) = http("GET / HTTP/1.1\r\nHost: 127.0.0.1:PORT\r\n\r\n");
        assert_eq!(st, "HTTP/1.1 200 OK");
        assert!(body.contains("<html"));
        let api =
            "POST /api/status HTTP/1.1\r\nHost: localhost:PORT\r\nContent-Length: 2\r\n\r\n{}";
        let (st, body) = http(api);
        assert_eq!(st, "HTTP/1.1 200 OK");
        assert!(body.contains("\"version\""));
        let (st, _) = http("GET / HTTP/1.1\r\nHost: evil.example:PORT\r\n\r\n");
        assert_eq!(st, "HTTP/1.1 403 Forbidden");
        let cross = "POST /api/status HTTP/1.1\r\nHost: 127.0.0.1:PORT\r\nOrigin: https://evil.example\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(http(cross).0, "HTTP/1.1 403 Forbidden");
        let (st, _) = http("GET /nope HTTP/1.1\r\nHost: 127.0.0.1:PORT\r\n\r\n");
        assert_eq!(st, "HTTP/1.1 404 Not Found");
    }
}
