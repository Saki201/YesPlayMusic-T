//! 统一原生音频输入源，支持本地文件、原生缓存文件、HTTP 流与内存测试缓冲。
//!
//! 顺序读取仅持有当前网络块。定位时按需发起 Range 请求，保留整流写缓存的机会。

use axum::body::Bytes;
use std::fs::File;
#[cfg(test)]
use std::io::Cursor;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use symphonia::core::io::MediaSource;

pub struct LocalFileSource {
    file: File,
    len: u64,
}

impl LocalFileSource {
    pub fn open(file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }
}

impl Read for LocalFileSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for LocalFileSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl MediaSource for LocalFileSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[cfg(test)]
pub struct MemorySource {
    cursor: Cursor<Vec<u8>>,
    len: u64,
}

#[cfg(test)]
impl MemorySource {
    pub fn new(bytes: Vec<u8>) -> Self {
        let len = bytes.len() as u64;
        Self {
            cursor: Cursor::new(bytes),
            len,
        }
    }
}

#[cfg(test)]
impl Read for MemorySource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.cursor.read(buf)
    }
}

#[cfg(test)]
impl Seek for MemorySource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(pos)
    }
}

#[cfg(test)]
impl MediaSource for MemorySource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

const LOCAL_AUDIO_SERVICE_PORT: u16 = 27232;

static LOCAL_AUDIO_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn local_audio_client() -> Result<reqwest::Client, String> {
    LOCAL_AUDIO_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .no_gzip()
                .no_deflate()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(|e| format!("NETWORK: 初始化本地音频客户端失败 ({e})"))
        })
        .clone()
}

fn is_local_audio_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port_or_known_default() == Some(LOCAL_AUDIO_SERVICE_PORT)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.path(), "/audio-proxy" | "/local/audio")
}

// 每个解码器只有一个网络读取者。标志覆盖后续同步读取，通知中断正在等待的请求。
#[derive(Default)]
pub struct DecodeCancel {
    stopped: AtomicBool,
    wake: tokio::sync::Notify,
}

impl DecodeCancel {
    pub(super) fn cancel(&self) {
        self.stopped.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// 顺序播放持续消费同一响应。定位仅修改逻辑位置，下一次读取才决定是否重新请求。
pub struct HttpRangeSource {
    url: String,
    client: reqwest::Client,
    rt: tokio::runtime::Handle,
    cancelled: Arc<DecodeCancel>,
    total_len: Option<u64>,
    etag: Option<String>,
    pos: u64,
    response: reqwest::Response,
    response_end: Option<u64>,
    chunk_start: u64,
    chunk: Bytes,
}

// 使用与解码线程相同的取消标志，避免切歌时 join 等到整个网络超时。
// 超时只覆盖本次等待，播放器暂停或环缓已满时没有读请求计时。
fn receive<T>(
    rt: &tokio::runtime::Handle,
    cancelled: &DecodeCancel,
    pending: impl std::future::Future<Output = reqwest::Result<T>>,
) -> io::Result<T> {
    rt.block_on(async {
        tokio::select! {
            biased;
            _ = cancelled.wake.notified() => Err(io::Error::new(io::ErrorKind::ConnectionAborted, "CANCELLED")),
            result = tokio::time::timeout(Duration::from_secs(30), pending) => {
                result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "NETWORK_TIMEOUT"))?
                    .map_err(|_| io::Error::other("NETWORK: 音频流读取失败"))
            }
        }
    })
}

fn response_bounds(
    resp: &reqwest::Response,
    offset: u64,
) -> io::Result<(Option<u64>, Option<u64>)> {
    if resp
        .headers()
        .get_all(reqwest::header::CONTENT_ENCODING)
        .iter()
        .any(|value| {
            !value
                .to_str()
                .is_ok_and(|encoding| encoding.eq_ignore_ascii_case("identity"))
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "NETWORK: 音频 Range 响应必须使用原始字节",
        ));
    }
    let length = resp.content_length();
    match resp.status().as_u16() {
        200 if offset == 0 => Ok((length, length)),
        206 => {
            let (_, end, total) = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(crate::download::parse_content_range_strict)
                .filter(|&(start, end, _)| {
                    start == offset && length.is_none_or(|len| len == end + 1 - start)
                })
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "NETWORK: 音频响应区间不匹配")
                })?;
            Ok((Some(end + 1), Some(total)))
        }
        code => Err(io::Error::other(format!("SOURCE_UNAVAILABLE: HTTP {code}"))),
    }
}

impl HttpRangeSource {
    pub fn open(
        url: String,
        rt: tokio::runtime::Handle,
        cancelled: Arc<DecodeCancel>,
    ) -> Result<Self, String> {
        if cancelled.is_cancelled() {
            return Err("CANCELLED".into());
        }
        // 各首曲流共享连接池，Range 偏移始终按原始文件字节计算。
        let client = if is_local_audio_url(&url) {
            local_audio_client()?
        } else {
            crate::net_guard::validate_public_url(&url)
                .map_err(|error| format!("NETWORK: {error}"))?;
            rt.block_on(crate::net_guard::shared_http_client(
                None,
                Duration::from_secs(10),
            ))?
        };
        // 代理按完整 206 响应旁路写缓存。开放区间允许首包解码与后续写盘并行。
        Self::open_with_client(url, rt, cancelled, client)
    }

    fn open_with_client(
        url: String,
        rt: tokio::runtime::Handle,
        cancelled: Arc<DecodeCancel>,
        client: reqwest::Client,
    ) -> Result<Self, String> {
        let request = client
            .get(&url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .header(reqwest::header::RANGE, "bytes=0-");
        let response = receive(&rt, &cancelled, request.send()).map_err(|e| e.to_string())?;
        let (response_end, total_len) = response_bounds(&response, 0).map_err(|e| e.to_string())?;
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .filter(|value| crate::download::is_strong_etag(value))
            .map(str::to_owned);
        Ok(Self {
            url,
            client,
            rt,
            cancelled,
            total_len,
            etag,
            pos: 0,
            response,
            response_end,
            chunk_start: 0,
            chunk: Bytes::new(),
        })
    }

    #[cfg(test)]
    fn open_test(
        url: String,
        rt: tokio::runtime::Handle,
        cancelled: Arc<DecodeCancel>,
    ) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .no_gzip()
            .no_deflate()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| error.to_string())?;
        Self::open_with_client(url, rt, cancelled, client)
    }

    fn restart(&mut self, offset: u64) -> io::Result<()> {
        let mut request = self
            .client
            .get(&self.url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .header(reqwest::header::RANGE, format!("bytes={offset}-"));
        if let Some(tag) = &self.etag {
            request = request.header(reqwest::header::IF_RANGE, tag);
        }
        let response = receive(&self.rt, &self.cancelled, request.send())?;
        let (end, total) = response_bounds(&response, offset)?;
        let tag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok());
        if self
            .total_len
            .zip(total)
            .is_some_and(|(len, new_len)| len != new_len)
            || self
                .etag
                .as_deref()
                .is_some_and(|expected| Some(expected) != tag)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "NETWORK: 音频内容已变更",
            ));
        }
        self.total_len = total.or(self.total_len);
        self.response = response;
        self.response_end = end.or(self.total_len);
        self.chunk_start = offset;
        self.chunk = Bytes::new();
        Ok(())
    }
}

impl Read for HttpRangeSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.total_len.is_some_and(|len| self.pos >= len) {
            return Ok(0);
        }
        loop {
            if self.cancelled.is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "CANCELLED",
                ));
            }
            let next = self.chunk_start + self.chunk.len() as u64;
            if (self.chunk_start..next).contains(&self.pos) {
                let available = &self.chunk[(self.pos - self.chunk_start) as usize..];
                let count = buf.len().min(available.len());
                buf[..count].copy_from_slice(&available[..count]);
                self.pos += count as u64;
                return Ok(count);
            }

            if self.response.status().as_u16() == 206 {
                // 上游可能对单次响应限长。仅在读完该段或跳出当前块时续取。
                if self.pos != next || Some(next) == self.response_end {
                    self.restart(self.pos)?;
                }
            } else if self.pos < self.chunk_start {
                // 不支持 Range 的服务只能从头重读，向前跳转则沿用当前响应。
                self.restart(0)?;
            }
            let next = self.chunk_start + self.chunk.len() as u64;
            let Some(chunk) = receive(&self.rt, &self.cancelled, self.response.chunk())? else {
                if self.response_end.is_some_and(|end| next != end) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "NETWORK: 音频流提前中断",
                    ));
                }
                self.total_len = Some(next);
                return Ok(0);
            };
            if self
                .response_end
                .is_some_and(|end| chunk.len() as u64 > end - next)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "NETWORK: 音频流超出声明范围",
                ));
            }
            self.chunk_start = next;
            self.chunk = chunk;
        }
    }
}

impl Seek for HttpRangeSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.pos = match pos {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => self
                .total_len
                .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "未知音频流长度"))?
                .checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "定位超出范围"))?;
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.total_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    // 每次请求都由本地服务检查 Range 头，超出脚本的请求会因端口已关闭而失败。
    fn open_source(
        serve: impl FnOnce(TcpListener) + Send + 'static,
    ) -> (
        HttpRangeSource,
        tokio::runtime::Runtime,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let server = thread::spawn(move || serve(listener));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let source =
            HttpRangeSource::open_test(url, rt.handle().clone(), Arc::new(DecodeCancel::default()))
                .unwrap();
        (source, rt, server)
    }

    fn request(listener: &TcpListener, offset: usize) -> std::net::TcpStream {
        let (socket, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(&socket).lines().map(Result::unwrap);
        let range = format!("range: bytes={offset}-");
        let headers: Vec<_> = lines.by_ref().take_while(|l| !l.is_empty()).collect();
        assert!(headers.iter().any(|l| l.eq_ignore_ascii_case(&range)));
        assert!(headers
            .iter()
            .any(|l| l.eq_ignore_ascii_case("accept-encoding: identity")));
        socket
    }

    #[test]
    fn rejects_loopback_and_internal_urls_outside_the_audio_routes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let result = HttpRangeSource::open(
            format!("http://{address}/admin"),
            rt.handle().clone(),
            Arc::new(DecodeCancel::default()),
        );
        assert!(result.is_err());
        assert!(listener.accept().is_err());
        assert!(!is_local_audio_url(&format!(
            "http://{address}/audio-proxy?token=x"
        )));
        assert!(!is_local_audio_url(
            "http://user@127.0.0.1:27232/audio-proxy?token=x"
        ));
        assert!(!is_local_audio_url("http://127.0.0.1:27232/admin"));
        assert!(is_local_audio_url(
            "http://127.0.0.1:27232/audio-proxy?token=x"
        ));
        assert!(is_local_audio_url(
            "http://127.0.0.1:27232/local/audio?id=local%3Ax"
        ));
    }

    fn partial(socket: &mut std::net::TcpStream, from: usize, to: usize, total: usize) {
        let len = to - from;
        let end = to - 1;
        write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{end}/{total}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n").unwrap();
        let body: Vec<u8> = (from..to).map(|i| (i % 251) as u8).collect();
        socket.write_all(&body).unwrap();
    }

    #[test]
    fn sequential_stream_uses_one_request_and_seeks_only_on_read() {
        const SIZE: usize = 1024 * 1024 + 13;
        let (mut source, _rt, server) = open_source(|listener| {
            partial(&mut request(&listener, 0), 0, SIZE, SIZE);
            partial(&mut request(&listener, 91), 91, 123, SIZE);
        });
        assert_eq!(source.byte_len(), Some(SIZE as u64));
        let mut data = Vec::new();
        source.read_to_end(&mut data).unwrap();
        assert_eq!(data.len(), SIZE);
        assert!(data.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
        source.seek(SeekFrom::Start(35)).unwrap();
        source.seek(SeekFrom::Current(56)).unwrap();
        let mut buf = [0; 32];
        source.read_exact(&mut buf).unwrap();
        assert_eq!(buf, data[91..123]);
        source.seek(SeekFrom::End(0)).unwrap();
        assert_eq!(source.read(&mut buf).unwrap(), 0);
        server.join().unwrap();
    }

    #[test]
    fn consecutive_tracks_share_the_http_client_pool() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for body in [b"one", b"two"] {
                let mut socket = request(&listener, 0);
                socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/3\r\nContent-Length: 3\r\nConnection: close\r\n\r\n").unwrap();
                socket.write_all(body).unwrap();
            }
        });
        let rt = tokio::runtime::Runtime::new().unwrap();
        for expected in [b"one", b"two"] {
            let mut source = HttpRangeSource::open_test(
                url.clone(),
                rt.handle().clone(),
                Arc::new(DecodeCancel::default()),
            )
            .unwrap();
            let mut body = Vec::new();
            source.read_to_end(&mut body).unwrap();
            assert_eq!(body, expected);
        }
        server.join().unwrap();
    }

    #[test]
    fn capped_ranges_continue_at_exact_boundary_and_reject_wrong_offset() {
        let (mut source, _rt, server) = open_source(|listener| {
            partial(&mut request(&listener, 0), 0, 8, 32);
            partial(&mut request(&listener, 8), 8, 24, 32);
            partial(&mut request(&listener, 24), 0, 8, 32);
        });
        let mut data = Vec::new();
        let error = source.read_to_end(&mut data).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(data, (0..24).collect::<Vec<u8>>());
        server.join().unwrap();
    }

    #[test]
    fn non_range_stream_discards_skipped_bytes_and_restarts_for_backward_seek() {
        let (mut source, _rt, server) = open_source(|listener| {
            for _ in 0..2 {
                let mut socket = request(&listener, 0);
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
                    .unwrap();
                socket.write_all(&vec![7; 512 * 1024]).unwrap();
                socket.write_all(b"last").unwrap();
            }
        });
        source.seek(SeekFrom::Start(512 * 1024)).unwrap();
        let mut data = Vec::new();
        source.read_to_end(&mut data).unwrap();
        assert_eq!(data, b"last");
        assert_eq!(source.byte_len(), Some(512 * 1024 + 4));
        source.rewind().unwrap();
        source.read_to_end(&mut data).unwrap();
        assert_eq!(data[4], 7);
        server.join().unwrap();
    }

    #[test]
    fn rejects_content_encoding_before_reading_the_audio_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let mut socket = request(&listener, 0);
            let mut gzip =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gzip.write_all(b"encoded audio").unwrap();
            let body = gzip.finish().unwrap();
            write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{}\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() - 1, body.len(), body.len()).unwrap();
            socket.write_all(&body).unwrap();
        });
        let rt = tokio::runtime::Runtime::new().unwrap();
        let opened =
            HttpRangeSource::open_test(url, rt.handle().clone(), Arc::new(DecodeCancel::default()));
        assert!(
            opened.is_err(),
            "压缩传输的字节位置不能用作解码后的 Range 定位"
        );
        server.join().unwrap();
    }

    #[test]
    fn cancellation_before_network_wait_is_retained() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cancel = DecodeCancel::default();
        cancel.cancel();
        let result = receive(rt.handle(), &cancel, async { Ok(()) });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    }

    #[test]
    fn cancellation_interrupts_a_stalled_body() {
        let (release, wait) = std::sync::mpsc::channel();
        let (mut source, _rt, server) = open_source(move |listener| {
            let mut socket = request(&listener, 0);
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n\r\n")
                .unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let cancelled = source.cancelled.clone();
        let cancel = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            cancelled.cancel();
        });
        let error = source.read(&mut [0; 4]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        release.send(()).unwrap();
        cancel.join().unwrap();
        server.join().unwrap();
    }
}
