//! Minimal in-process HTTP/1.1 server for provider tests (no network needed).

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Debug)]
pub struct Canned {
    pub path_prefix: &'static str,
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

impl Canned {
    pub fn json(path_prefix: &'static str, body: &str) -> Self {
        Self { path_prefix, status: 200, headers: vec![], body: body.to_owned() }
    }

    pub fn status(path_prefix: &'static str, status: u16) -> Self {
        Self { path_prefix, status, headers: vec![], body: "{}".into() }
    }
}

/// Raw request heads received, for asserting paths and headers.
pub type Seen = Arc<Mutex<Vec<String>>>;

/// Start a server answering with the first `Canned` whose prefix matches the
/// request path. Returns its base URL and the captured requests.
pub async fn serve(routes: Vec<Canned>) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let seen2 = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let routes = routes.clone();
            let seen = seen2.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let mut n = 0;
                loop {
                    let Ok(r) = sock.read(&mut buf[n..]).await else { return };
                    if r == 0 {
                        return;
                    }
                    n += r;
                    if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                seen.lock().unwrap().push(head);
                let c = routes
                    .iter()
                    .find(|c| path.starts_with(c.path_prefix))
                    .cloned()
                    .unwrap_or_else(|| Canned::status("/", 404));
                let mut resp = format!(
                    "HTTP/1.1 {} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                    c.status,
                    c.body.len()
                );
                for (k, v) in &c.headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                resp.push_str(&c.body);
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen)
}

/// A non-HTTPS-only client for talking to the test server.
pub fn client() -> crate::Http {
    crate::Http::for_monitoring(std::time::Duration::from_secs(5)).unwrap()
}
