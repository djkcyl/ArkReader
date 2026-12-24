use anyhow::{ensure, Context, Result};
use futures_util::{Stream, StreamExt};
use http::StatusCode;
use serde::de::DeserializeOwned;
use std::{ffi::CString, sync::Arc, time::Duration};
use url::Url;

unsafe extern "C" {
    fn ark_net_start(url: *const u8, timeout: u32) -> u32;
    fn ark_net_meta(id: u32, data: *mut u8, capacity: usize) -> i32;
    fn ark_net_read(id: u32, data: *mut u8, capacity: usize) -> i32;
    fn ark_net_close(id: u32);
}
struct Ticket(u32);
impl Drop for Ticket {
    fn drop(&mut self) {
        unsafe {
            ark_net_close(self.0);
        }
    }
}
#[derive(Clone)]
pub struct Client;
pub struct Request {
    url: Url,
    timeout: Option<Duration>,
}
pub struct Response {
    ticket: Arc<Ticket>,
    status: StatusCode,
}
impl Client {
    pub fn new() -> Self {
        Self
    }
    pub fn get(&self, url: Url) -> Request {
        Request { url, timeout: None }
    }
}
impl Request {
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
    pub async fn send(self) -> Result<Response> {
        let url = CString::new(self.url.as_str())?;
        let ticket = Arc::new(Ticket(unsafe {
            ark_net_start(
                url.as_ptr().cast(),
                self.timeout.map_or(0, |timeout| {
                    timeout.as_millis().min(u128::from(u32::MAX)) as u32
                }),
            )
        }));
        let meta = read_meta(&ticket).await?;
        if let Some(error) = meta["error"].as_str() {
            anyhow::bail!("{error}");
        }
        Ok(Response {
            ticket,
            status: StatusCode::from_u16(
                meta["status"].as_u64().context("Missing HTTP status")? as u16
            )?,
        })
    }
}
async fn read_meta(ticket: &Ticket) -> Result<serde_json::Value> {
    loop {
        let size = unsafe { ark_net_meta(ticket.0, std::ptr::null_mut(), 0) };
        if size == -2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            continue;
        }
        ensure!(size > 0 && size < 1024 * 1024, "浏览器网络请求失败。");
        let mut bytes = vec![0; size as usize];
        ensure!(
            unsafe { ark_net_meta(ticket.0, bytes.as_mut_ptr(), bytes.len()) } == size,
            "HTTP response metadata changed"
        );
        return Ok(serde_json::from_slice(&bytes)?);
    }
}
fn read_error(ticket: &Ticket) -> Option<String> {
    let size = unsafe { ark_net_meta(ticket.0, std::ptr::null_mut(), 0) };
    if size <= 0 || size >= 1024 * 1024 {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    if unsafe { ark_net_meta(ticket.0, bytes.as_mut_ptr(), bytes.len()) } != size {
        return None;
    }
    let meta: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    meta["error"].as_str().map(str::to_owned)
}
impl Response {
    pub fn error_for_status(self) -> Result<Self> {
        ensure!(
            self.status.is_success(),
            "资源请求失败：HTTP {}",
            self.status
        );
        Ok(self)
    }
    pub fn bytes_stream(self) -> impl Stream<Item = Result<Vec<u8>>> + Send {
        futures_util::stream::unfold(Some(self.ticket), |state| async move {
            let ticket = state?;
            loop {
                let mut bytes = vec![0; 65536];
                let size = unsafe { ark_net_read(ticket.0, bytes.as_mut_ptr(), bytes.len()) };
                if size == -2 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
                if size < 0 {
                    let message = read_error(&ticket).map_or_else(
                        || "资源下载中断，请重试。".to_owned(),
                        |detail| format!("资源下载中断（{detail}），请重试。"),
                    );
                    return Some((Err(anyhow::anyhow!("{message}")), None));
                }
                if size == 0 {
                    return None;
                }
                bytes.truncate(size as usize);
                return Some((Ok(bytes), Some(ticket)));
            }
        })
        .boxed()
    }
    pub async fn json<T: DeserializeOwned>(self) -> Result<T> {
        let mut stream = self.bytes_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            bytes.extend(chunk?);
            ensure!(bytes.len() <= 64 * 1024 * 1024, "资源清单超过大小限制。");
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}
