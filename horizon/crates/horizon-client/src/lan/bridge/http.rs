//! The bridge's HTTP/1.1 server: one thread per connection, JSON bodies, `Connection: close`.

use super::Bridge;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

const MAX_BODY: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 64;

pub fn serve(bridge: Arc<Bridge>, listener: TcpListener) {
    let open = Arc::new(AtomicUsize::new(0));
    let _ = std::thread::Builder::new()
        .name("leaf-bridge".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    continue;
                }
                open.fetch_add(1, Ordering::Relaxed);
                let (bridge, open) = (bridge.clone(), open.clone());
                let _ = std::thread::Builder::new()
                    .name("leaf-bridge-conn".into())
                    .spawn(move || {
                        let _ = connection(&bridge, stream);
                        open.fetch_sub(1, Ordering::Relaxed);
                    });
            }
        });
}

fn eq_const(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn reply(stream: &mut TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        410 => "Gone",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

fn connection(bridge: &Bridge, mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.by_ref().take(4096).read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return reply(&mut stream, 400, &json!({"error": "bad_request"}));
    };
    let (method, target) = (method.to_owned(), target.to_owned());
    let (mut length, mut auth) = (0usize, String::new());
    for _ in 0..100 {
        let mut h = String::new();
        reader.by_ref().take(8192).read_line(&mut h)?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = v.trim().parse().unwrap_or(0),
                "authorization" => auth = v.trim().to_owned(),
                _ => {}
            }
        }
    }
    let token = auth.strip_prefix("Bearer ").unwrap_or("");
    if !eq_const(token.as_bytes(), bridge.secret.as_bytes()) {
        return reply(&mut stream, 401, &json!({"error": "unauthorized"}));
    }
    if length > MAX_BODY {
        return reply(&mut stream, 413, &json!({"error": "too_large"}));
    }
    let mut raw = vec![0u8; length];
    reader.read_exact(&mut raw)?;
    let body: Value = if raw.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&raw) {
            Ok(v) => v,
            Err(_) => return reply(&mut stream, 400, &json!({"error": "bad_json"})),
        }
    };
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target.as_str(), ""),
    };
    let query: HashMap<String, String> = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (percent_decode(k), percent_decode(v)))
        .collect();
    let (status, out) = bridge.handle(&method, path, &query, &body);
    reply(&mut stream, status, &out)
}
