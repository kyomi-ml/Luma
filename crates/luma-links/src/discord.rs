//! Discord IPC. One actor owns the socket, publication budget and most recent card.
//! The player never asks for user credentials and never calls Discord over HTTP.
use crate::{Notify, Reply, media};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until, timeout},
};
use uuid::Uuid;
const ERROR: &str = "Проверьте Discord и Application ID";
const TIMEOUT: Duration = Duration::from_secs(4);
const WINDOW: Duration = Duration::from_millis(20050);
const LINE: Duration = Duration::from_millis(4050);
const MAX_FRAME: usize = 1024 * 1024;

fn field(label: &str) -> String {
    let mut s: String = label.chars().take(120).collect();
    if s.chars().count() == 1 {
        s.push(' ')
    }
    s
}
fn label(v: &Value) -> String {
    let clean = media::text(v);
    if let Some(raw) = v.as_str()
        && !clean.is_empty()
        && clean == raw.trim_matches(' ')
    {
        return raw.to_owned();
    }
    clean
}

fn activity(track: &Value) -> Value {
    if media::hidden(track) {
        return Value::Null;
    }
    let title = label(&track["title"]);
    if title.is_empty() {
        return Value::Null;
    }
    let artist = label(&track["artist"]);
    let line = media::line(&track["line"]);
    let mut data = json!({"type":2,"details":field(&title)});
    if !line.is_empty() {
        data["status_display_type"] = json!(1);
        data["state"] = json!(field(&line));
        if !artist.is_empty() {
            data["details"] = json!(field(&format!("{title} — {artist}")));
        }
    } else if !artist.is_empty() {
        data["state"] = json!(field(&artist))
    }
    if let Some(art) = media::cover(&track["cover"]) {
        data["assets"] = json!({"large_image":art,"large_text":field(&title)});
    }
    let valid = |k: &str| {
        track[k]
            .as_u64()
            .filter(|n| (1..=9007199254740991).contains(n))
    };
    let end = valid("end");
    if let Some(e) = end {
        data["timestamps"]["end"] = json!(e)
    }
    if let Some(s) = valid("start").filter(|s| end.is_none_or(|e| *s < e)) {
        data["timestamps"]["start"] = json!(s)
    }
    data
}
fn same(a: &Value, b: &Value) -> bool {
    a["details"] == b["details"]
        && a["status_display_type"] == b["status_display_type"]
        && (a["status_display_type"] == 1 || a["state"] == b["state"])
        && a["assets"]["large_image"] == b["assets"]["large_image"]
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn packet(card: &Value) -> Value {
    json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":card},"nonce":Uuid::new_v4().to_string()})
}
trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}
type Pipe = Box<dyn Stream>;
type Connector = Box<dyn FnMut() -> Option<Pipe> + Send>;
#[cfg(windows)]
fn connect() -> Option<Pipe> {
    (0..10).find_map(|n| {
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(format!(r"\\.\pipe\discord-ipc-{n}"))
            .ok()
            .map(|p| Box::new(p) as Pipe)
    })
}
#[cfg(not(windows))]
fn connect() -> Option<Pipe> {
    None
}

async fn write(pipe: &mut Pipe, op: u32, v: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(v)?;
    let mut frame = Vec::with_capacity(data.len() + 8);
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(data.len() as u32).to_le_bytes());
    frame.extend(data);
    timeout(Duration::from_secs(1), pipe.write_all(&frame)).await?
}
fn decode(buffer: &mut Vec<u8>) -> io::Result<Option<(u32, Value)>> {
    if buffer.len() < 8 {
        return Ok(None);
    }
    let op = u32::from_le_bytes(buffer[..4].try_into().unwrap());
    let size = u32::from_le_bytes(buffer[4..8].try_into().unwrap()) as usize;
    if size > MAX_FRAME - 8 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if buffer.len() < size + 8 {
        return Ok(None);
    }
    let value = serde_json::from_slice(&buffer[8..8 + size])?;
    buffer.drain(..8 + size);
    Ok(Some((op, value)))
}
async fn read(pipe: &mut Option<Pipe>, buf: &mut Vec<u8>) -> io::Result<(u32, Value)> {
    let Some(pipe) = pipe else {
        return std::future::pending().await;
    };
    let mut block = [0; 4096];
    loop {
        if let Some(frame) = decode(buf)? {
            return Ok(frame);
        }
        // read() is cancel-safe. Partial frames survive a concurrent publish.
        let len = pipe.read(&mut block).await?;
        if len == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&block[..len]);
    }
}
struct Message {
    id: String,
    card: Value,
    answer: oneshot::Sender<Reply>,
}
pub struct Presence {
    tx: mpsc::Sender<Message>,
}
impl Presence {
    pub fn start(notify: Notify) -> Self {
        Self::with_connector(notify, Box::new(connect))
    }
    fn with_connector(notify: Notify, connect: Connector) -> Self {
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(Actor::default().run(rx, notify, connect));
        Self { tx }
    }
    pub async fn publish(&self, id: &Value, track: &Value) -> Reply {
        self.enqueue(id, track).await?.await.map_err(|_| ERROR)?
    }
    // Admission and acknowledgment are separate. Only the actor owns the
    // pipe and the rate limit. A newer line replaces a pending one there.
    pub async fn enqueue(
        &self,
        id: &Value,
        track: &Value,
    ) -> Result<oneshot::Receiver<Reply>, String> {
        let invalid = || "Проверьте Application ID Discord".to_string();
        let id = if id.is_null() || id == "" || id == false {
            ""
        } else {
            id.as_str().ok_or_else(invalid)?
        };
        if !id.is_empty()
            && (!(17..=20).contains(&id.len()) || !id.bytes().all(|c| c.is_ascii_digit()))
        {
            let _ = self.send("", Value::Null).await;
            return Err(invalid());
        }
        self.send(
            id,
            if id.is_empty() {
                Value::Null
            } else {
                activity(track)
            },
        )
        .await
    }
    async fn send(&self, id: &str, card: Value) -> Result<oneshot::Receiver<Reply>, String> {
        let (answer, rx) = oneshot::channel();
        self.tx
            .send(Message {
                id: id.into(),
                card,
                answer,
            })
            .await
            .map_err(|_| ERROR)?;
        Ok(rx)
    }
}

#[derive(Default)]
struct Actor {
    id: String,
    pipe: Option<Pipe>,
    buf: Vec<u8>,
    desired: Value,
    sent: Value,
    nonce: Value,
    timeout: Option<Instant>,
    retry: Option<Instant>,
    delayed: Option<Instant>,
    expiry: Option<Instant>,
    ready: bool,
    failures: u8,
    reports: VecDeque<Instant>,
    status: &'static str,
    answer: Option<oneshot::Sender<Reply>>,
}
impl Actor {
    fn settle(&mut self, answer: Reply) {
        if let Some(tx) = self.answer.take() {
            let _ = tx.send(answer);
        }
    }
    fn report(&mut self, notify: &Notify, s: &'static str) {
        if !self.desired.is_null() && self.status != s {
            self.status = s;
            notify("discord-status", json!({"id":self.id,"status":s}));
        }
    }
    fn disconnect(&mut self) {
        self.pipe = None;
        self.ready = false;
        self.delayed = None;
        self.timeout = None;
        self.nonce = Value::Null;
        self.sent = Value::Null;
        self.buf.clear();
    }
    async fn clear(&mut self) {
        if self.ready
            && !self.sent.is_null()
            && let Some(pipe) = self.pipe.as_mut()
        {
            let _ = write(pipe, 1, &packet(&Value::Null)).await;
        }
        self.disconnect();
        self.desired = Value::Null;
        self.retry = None;
        self.expiry = None;
        self.failures = 0;
        self.status = "";
        self.settle(Ok(Value::Null));
    }
    fn lost(&mut self, permanent: bool, notify: &Notify) {
        self.disconnect();
        if self.desired.is_null() {
            self.settle(Ok(Value::Null));
            return;
        }
        if permanent {
            self.report(notify, "error");
            self.settle(Err(ERROR.into()));
            self.desired = Value::Null;
            self.expiry = None;
        } else {
            self.report(notify, "retrying");
            self.settle(Ok(json!("retrying")));
            self.retry =
                Some(Instant::now() + Duration::from_secs((1u64 << self.failures.min(5)).min(30)));
            self.failures = self.failures.saturating_add(1);
        }
    }
    async fn open(&mut self, connect: &mut Connector, notify: &Notify) {
        self.retry = None;
        let Some(mut pipe) = connect() else {
            return self.lost(false, notify);
        };
        if write(&mut pipe, 0, &json!({"v":1,"client_id":self.id}))
            .await
            .is_err()
        {
            return self.lost(false, notify);
        }
        self.timeout = Some(Instant::now() + TIMEOUT);
        self.pipe = Some(pipe);
    }
    async fn publish(&mut self, notify: &Notify) {
        self.delayed = None;
        let time = Instant::now();
        if self.desired.is_null() || !self.ready {
            return;
        }
        if self.sent == self.desired {
            if self.nonce.is_null() {
                self.settle(Ok(Value::Null));
            }
            return;
        }
        while self.reports.front().is_some_and(|t| time >= *t + WINDOW) {
            self.reports.pop_front();
        }
        let same = same(&self.sent, &self.desired);
        let mut after = time;
        if self.reports.len() >= 5 {
            after = after.max(self.reports[0] + WINDOW)
        }
        if same
            && self.desired["status_display_type"] == 1
            && let Some(last) = self.reports.back()
        {
            after = after.max(*last + LINE)
        }
        if after > time {
            self.delayed = Some(after);
            if same || self.sent.is_null() {
                return;
            }
            self.sent = Value::Null;
        } else {
            self.reports.push_back(time);
            self.sent = self.desired.clone();
        }
        let packet = packet(&self.sent);
        self.nonce = packet["nonce"].clone();
        self.timeout = Some(time + TIMEOUT);
        if let Some(pipe) = self.pipe.as_mut()
            && write(pipe, 1, &packet).await.is_err()
        {
            self.lost(false, notify)
        }
    }
    async fn receive(&mut self, frame: io::Result<(u32, Value)>, notify: &Notify) {
        let Ok((op, evt)) = frame else {
            return self.lost(false, notify);
        };
        if op == 2 || evt.is_null() {
            return self.lost(evt["code"] == 4000, notify);
        }
        if op == 3 {
            if let Some(pipe) = self.pipe.as_mut()
                && write(pipe, 4, &evt).await.is_err()
            {
                self.lost(false, notify)
            }
            return;
        }
        if op != 1 || (!evt["nonce"].is_null() && evt["nonce"] != self.nonce) {
            return;
        }
        if evt["evt"] == "ERROR" {
            return self.lost(true, notify);
        }
        if evt["evt"] == "READY" && !self.ready {
            self.ready = true;
            self.timeout = None;
            self.publish(notify).await;
        } else if evt["cmd"] == "SET_ACTIVITY"
            && self.ready
            && !self.nonce.is_null()
            && evt["nonce"] == self.nonce
        {
            self.timeout = None;
            self.nonce = Value::Null;
            self.failures = 0;
            if self.sent == self.desired {
                self.report(notify, "connected");
                self.settle(Ok(Value::Null));
            }
        }
    }
    fn expired(&self) -> bool {
        self.desired["timestamps"]["end"]
            .as_u64()
            .is_some_and(|t| t <= now())
    }

    async fn run(
        mut self,
        mut rx: mpsc::Receiver<Message>,
        notify: Notify,
        mut connect: Connector,
    ) {
        loop {
            if self.expired() {
                self.clear().await
            }
            let due = [self.timeout, self.retry, self.delayed, self.expiry]
                .into_iter()
                .flatten()
                .min();
            let wait = async move {
                if let Some(t) = due {
                    sleep_until(t).await
                } else {
                    std::future::pending::<()>().await
                }
            };
            tokio::select! {
                req=rx.recv()=>{
                    let Some(msg)=req else{self.clear().await;return};
                    self.settle(Ok(Value::Null));
                    if msg.id!=self.id || msg.card.is_null(){self.clear().await;}
                    self.id=msg.id;
                    self.answer=Some(msg.answer);
                    self.desired=msg.card;
                    self.expiry=self.desired["timestamps"]["end"].as_u64().map(|ts|Instant::now()+Duration::from_secs(ts.saturating_sub(now()).min(86400)));
                    if self.desired.is_null() || self.expired(){self.clear().await}
                    else if self.retry.is_some(){self.settle(Ok(json!("retrying")));}
                    else if self.ready{self.publish(&notify).await;}
                    else if self.pipe.is_none(){self.open(&mut connect,&notify).await;}
                }
                event=read(&mut self.pipe,&mut self.buf)=>{
                    if self.expired(){self.clear().await}else{self.receive(event,&notify).await}
                }
                _=wait=>{
                    let time=Instant::now();
                    let due=|ts:Option<Instant>|ts.is_some_and(|t|t<=time);
                    if self.expired() || due(self.expiry){self.clear().await}
                    else if due(self.timeout){self.lost(false,&notify)}
                    else if due(self.retry){self.open(&mut connect,&notify).await}
                    else if due(self.delayed){self.publish(&notify).await}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CLIENT: &str = "1234567890123456789";
    fn track() -> Value {
        json!({"title":"Still","artist":"Maker","cover":"https://avatars.yandex.net/get-music-content/42/aa.1/orig","start":21,"end":now()+360})
    }
    #[test]
    fn safe_redaction_and_cover() {
        let mut t = track();
        t["line"] = json!("Evening?");
        let a = activity(&t);
        assert_eq!(
            a["assets"]["large_image"],
            "https://avatars.yandex.net/get-music-content/42/aa.1/400x400"
        );
        assert_eq!(a["state"], "Evening?");
        assert_eq!(a["details"], "Still — Maker");
        t["cover"] =
            json!("https://music-avatars.music.yandex.net/get-music-content/42/aa.1/100x100");
        assert_eq!(activity(&t)["assets"], a["assets"]);
        t["line"] = json!("token=bad");
        t["cover"] = json!("file:///c:/private");
        let b = activity(&t);
        assert_eq!(b["state"], "Maker");
        assert!(b["assets"].is_null());
        t["private"] = json!(true);
        assert_eq!(activity(&t), Value::Null);
        assert!(decode(&mut vec![1, 0, 0, 0, 255, 255, 255, 255]).is_err());
    }
    #[tokio::test]
    async fn offline_and_revocation() {
        let p = Presence::with_connector(Arc::new(|_, _| {}), Box::new(|| None));
        assert!(p.publish(&json!("id"), &track()).await.is_err());
        assert_eq!(
            p.publish(&json!(CLIENT), &track()).await.unwrap(),
            "retrying"
        );
        assert!(
            p.publish(&Value::Null, &Value::Null)
                .await
                .unwrap()
                .is_null()
        );
    }

    use std::sync::Arc;
    #[tokio::test(start_paused = true)]
    async fn native_queue_revokes_in_order_before_a_delayed_ack() {
        let (client, server) = tokio::io::duplex(8192);
        let mut server = Some(Box::new(server) as Pipe);
        let mut client = Some(Box::new(client) as Pipe);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let dir = tempfile::tempdir().unwrap();
        let links = crate::Links {
            presence: Presence::with_connector(
                Arc::new(move |_, v| tx.send(v).unwrap()),
                Box::new(move || client.take()),
            ),
            remote: crate::phone::Remote::new(Arc::new(|_, _| {})),
            obs: Default::default(),
            widget: crate::widget::Widget::new(dir.path()),
        };
        let mut buf = vec![];
        let mut t = track();
        t["line"] = json!("Test line 1");
        let before = Instant::now();
        // The native host processes these calls serially. The IPC actor must
        // see a revoke even if Discord has not acknowledged the first line.
        timeout(Duration::from_millis(100), async {
            links
                .call("__queuePresence", &[json!(CLIENT), t.clone()])
                .await
                .unwrap();
            assert_eq!(read(&mut server, &mut buf).await.unwrap().0, 0);
            write(server.as_mut().unwrap(), 1, &json!({"evt":"READY"}))
                .await
                .unwrap();
            let first = read(&mut server, &mut buf).await.unwrap().1;
            assert_eq!(first["args"]["activity"]["state"], "Test line 1");
            for n in 2..=30 {
                t["line"] = json!(format!("Test line {n}"));
                links
                    .call("__queuePresence", &[json!(CLIENT), t.clone()])
                    .await
                    .unwrap();
            }
            links
                .call("presence", &[Value::Null, Value::Null])
                .await
                .unwrap();
            let clear = read(&mut server, &mut buf).await.unwrap().1;
            assert_eq!(clear["cmd"], "SET_ACTIVITY");
            assert_eq!(clear["args"]["activity"], Value::Null);
            assert!(read(&mut server, &mut buf).await.is_err());
        })
        .await
        .expect("Discord ACK blocked the ordered native queue");
        assert!(before.elapsed() < LINE);
        tokio::time::advance(WINDOW + TIMEOUT).await;
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn handshake_ping_and_latest_ack_only() {
        let (client, server) = tokio::io::duplex(8192);
        let mut server = Some(Box::new(server) as Pipe);
        let mut client = Some(Box::new(client) as Pipe);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let p = Arc::new(Presence::with_connector(
            Arc::new(move |_, v| tx.send(v).unwrap()),
            Box::new(move || client.take()),
        ));
        let start = p.clone();
        let publish = tokio::spawn(async move { start.publish(&json!(CLIENT), &track()).await });
        let mut buf = Vec::new();
        let (op, hello) = read(&mut server, &mut buf).await.unwrap();
        assert_eq!(op, 0);
        assert_eq!(hello["client_id"], CLIENT);
        write(server.as_mut().unwrap(), 3, &json!({"n":1}))
            .await
            .unwrap();
        assert_eq!(
            read(&mut server, &mut buf).await.unwrap(),
            (4, json!({"n":1}))
        );
        write(server.as_mut().unwrap(), 1, &json!({"evt":"READY"}))
            .await
            .unwrap();
        let (_, cmd) = read(&mut server, &mut buf).await.unwrap();
        assert_eq!(cmd["args"]["activity"]["type"], 2);
        write(
            server.as_mut().unwrap(),
            1,
            &json!({"cmd":"SET_ACTIVITY","nonce":"stale"}),
        )
        .await
        .unwrap();
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
        write(server.as_mut().unwrap(), 1, &cmd).await.unwrap();
        assert!(publish.await.unwrap().is_ok());
        assert_eq!(rx.try_recv().unwrap()["status"], "connected");
        p.publish(&Value::Null, &Value::Null).await.unwrap();
        assert_eq!(
            read(&mut server, &mut buf).await.unwrap().1["args"]["activity"],
            Value::Null
        );
    }
}
