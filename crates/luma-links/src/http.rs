//! Small, bounded HTTP/1 listeners. An owner dropping Server revokes the
//! listener and all its active requests, including pending HTTP keep-alives.
use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{Request, Response, body::Incoming, header, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{
    convert::Infallible,
    future::Future,
    io,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::TcpListener, task::JoinSet};

pub type Body = UnsyncBoxBody<Bytes, io::Error>;
pub type HttpResponse = Response<Body>;
pub type HttpRequest = Request<Incoming>;

pub fn reply(status: u16, mime: &str, data: impl Into<Bytes>) -> HttpResponse {
    let body = Full::new(data.into())
        .map_err(|never| match never {})
        .boxed_unsync();
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .body(body)
        .expect("constant headers")
}

pub fn empty(status: u16) -> HttpResponse {
    reply(status, "text/plain; charset=utf-8", Bytes::new())
}

pub struct Server {
    address: SocketAddr,
    worker: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.worker.abort()
    }
}
impl Server {
    pub fn address(&self) -> SocketAddr {
        self.address
    }
    pub async fn bind<F, R>(ip: Ipv4Addr, limit: usize, handler: F) -> io::Result<Self>
    where
        F: Fn(HttpRequest, SocketAddr) -> R + Send + Sync + Clone + 'static,
        R: Future<Output = HttpResponse> + Send + 'static,
    {
        let listener = TcpListener::bind((ip, 0)).await?;
        let address = listener.local_addr()?;
        let host = address.to_string();
        let worker = tokio::spawn(async move {
            let mut active = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = active.join_next(),if !active.is_empty()=>continue,
                    result=listener.accept(),if active.len()<limit=>{
                        let (socket,remote)= match result {
                            Ok(pair)=>pair,
                            Err(_) =>{tokio::time::sleep(Duration::from_millis(100)).await;continue}
                        };
                        if ip.is_loopback() && remote.ip()!=ip { continue }
                        let host=host.clone();
                        let handler=handler.clone();
                        active.spawn(async move{
                            let service=service_fn(move|request:HttpRequest|{
                                let valid=request.headers().get(header::HOST).is_some_and(|s|s==host.as_str()) &&
                                    request.uri().authority().is_none();
                                let handler=handler.clone();
                                async move{
                                    Ok::<_,Infallible>(if valid{handler(request,remote).await}else{empty(403)})
                                }
                            });
                            let _=http1::Builder::new()
                                .timer(TokioTimer::new())
                                .keep_alive(false)
                                .max_buf_size(16384)
                                .header_read_timeout(Duration::from_secs(5))
                                .serve_connection(TokioIo::new(socket),service).await;
                        });
                    }
                }
            }
        });
        Ok(Self { address, worker })
    }
}

#[cfg(test)]
pub(crate) async fn get(host: &str, path: &str, headers: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut connection = tokio::net::TcpStream::connect(host).await.unwrap();
    connection
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{headers}\r\n").as_bytes())
        .await
        .unwrap();
    let mut data = String::new();
    tokio::time::timeout(Duration::from_secs(4), connection.read_to_string(&mut data))
        .await
        .unwrap()
        .unwrap();
    data
}
