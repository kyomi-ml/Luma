use crate::{
    Notify, Reply,
    http::{Server, empty, reply},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hyper::header;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    net::Ipv4Addr,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::time::Instant;
use uuid::Uuid;
const HTML: &str = include_str!("phone.html");

fn allowed(name: &str, ip: Ipv4Addr) -> bool {
    static LOCAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^(wi-?fi|ethernet|беспроводная сеть|подключение по локальной сети)( [0-9]+)?$",
        )
        .unwrap()
    });
    ip.is_private() && LOCAL.is_match(name)
}
async fn addresses() -> Vec<Ipv4Addr> {
    tokio::task::spawn_blocking(|| {
        if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|adapter| match adapter.ip() {
                std::net::IpAddr::V4(ip) if allowed(&adapter.name, ip) => Some(ip),
                _ => None,
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

struct Session {
    _server: Server,
    url: String,
    timer: tokio::task::JoinHandle<()>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.timer.abort()
    }
}

#[derive(Default)]
struct State {
    current: Option<Session>,
    revision: u64,
}
pub struct Remote {
    state: Arc<Mutex<State>>,
    notify: Notify,
}
impl Remote {
    pub fn new(notify: Notify) -> Self {
        Self {
            state: Default::default(),
            notify,
        }
    }
    pub async fn status(&self) -> Reply {
        let ips = addresses().await;
        let s = self.state.lock().unwrap();
        Ok(json!({"addresses":ips,"current":s.current.as_ref().map(|session|&session.url)}))
    }
    pub fn stop(&self) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.current = None;
        state.revision += 1;
        state.revision
    }
    pub async fn open(&self, value: &Value) -> Reply {
        let rev = self.stop();
        if value.is_null() || value == false || value == "" {
            return Ok(Value::Null);
        }
        let ip = value.as_str().and_then(|s| s.parse::<Ipv4Addr>().ok());
        match ip {
            Some(ip) if addresses().await.contains(&ip) => self.listen(ip, rev).await,
            _ => Err("Выберите Wi-Fi или Ethernet с локальным адресом".into()),
        }
    }

    async fn listen(&self, ip: Ipv4Addr, rev: u64) -> Reply {
        let mut random = [0_u8; 32];
        for chunk in random.chunks_exact_mut(16) {
            chunk.copy_from_slice(Uuid::new_v4().as_bytes());
        }
        let key = URL_SAFE_NO_PAD.encode(&random[..24]);
        let token = key.clone();
        let last = Arc::new(Mutex::new(None::<Instant>));
        let weak = Arc::downgrade(&self.state);
        let notify = self.notify.clone();
        let server=Server::bind(ip,6,move|req,_|{
            let (last,token,notify,weak)=(last.clone(),token.clone(),notify.clone(),weak.clone());
            async move{
                let Some(state)=weak.upgrade() else{return empty(403)};
                let s=state.lock().unwrap();
                if s.revision!=rev || s.current.is_none(){return empty(403)}
                if req.method()=="GET" && req.uri()=="/"{
                    let mut r=reply(200,"text/html; charset=utf-8",HTML);
                    r.headers_mut().insert(header::CONTENT_SECURITY_POLICY,header::HeaderValue::from_static(
                        "default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'"));
                    return r
                }
                let cmd=req.uri().path().strip_prefix('/').unwrap_or("");
                if req.method()!="POST" || !req.headers().get("x-player").is_some_and(|x|x==token.as_str())
                    || req.uri().query().is_some() || !matches!(cmd,"toggle"|"prev"|"next") {return empty(403)}
                let mut last=last.lock().unwrap();
                if last.is_some_and(|t|t.elapsed()<Duration::from_millis(250)){return empty(429)}
                *last=Some(Instant::now());
                drop(last);
                drop(s);
                notify("control",json!(cmd));
                empty(204)
            }
        }).await.map_err(|_|"Не удалось открыть пульт")?;
        let url = format!("http://{}/#{key}", server.address());
        let weak = Arc::downgrade(&self.state);
        let notify = self.notify.clone();
        let mut s = self.state.lock().unwrap();
        if s.revision != rev {
            return Ok(Value::Null);
        }
        let timer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            if let Some(state) = weak.upgrade() {
                let mut s = state.lock().unwrap();
                if s.revision != rev {
                    return;
                }
                s.current = None;
                drop(s);
                notify("remoteExpired", Value::Null);
            }
        });
        s.current = Some(Session {
            _server: server,
            url: url.clone(),
            timer,
        });
        Ok(json!(url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_eth_only() {
        for n in ["Ethernet 5", "Беспроводная сеть", "Wi-Fi", "WIFI 1"] {
            assert!(allowed(n, Ipv4Addr::new(172, 16, 1, 1)));
        }
        assert!(!allowed("Ethernet", Ipv4Addr::new(172, 15, 1, 1)));
        assert!(!allowed("Ethernet (VM)", Ipv4Addr::new(10, 0, 1, 1)));
        assert!(!allowed("Wi-Fi", Ipv4Addr::LOCALHOST));
    }
    #[tokio::test]
    async fn only_token_gated_controls() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpStream,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let r = Remote::new(Arc::new(move |n, v| tx.send((n.to_owned(), v)).unwrap()));
        let value = r.listen(Ipv4Addr::LOCALHOST, r.stop()).await.unwrap();
        let (host, key) = value.as_str().unwrap()[7..].split_once("/#").unwrap();
        for (command, token, expected) in [
            ("toggle", "invalid", 403),
            ("play", key, 403),
            ("next", key, 204),
            ("prev", key, 429),
        ] {
            let mut socket = TcpStream::connect(host).await.unwrap();
            socket
                .write_all(
                    format!(
                        "POST /{command} HTTP/1.1\r\nHost: {host}\r\nX-Player: {token}\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).await.unwrap();
            assert!(response.starts_with(&format!("HTTP/1.1 {expected}")));
        }
        assert_eq!(rx.try_recv().unwrap(), ("control".into(), json!("next")));
        assert!(rx.try_recv().is_err());
        r.stop();
        assert!(r.state.lock().unwrap().current.is_none());
    }
}
