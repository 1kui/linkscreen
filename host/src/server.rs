//! 极简 HTTP 服务：静态页 + MJPEG 流 + 状态接口。
//!
//! 用 MJPEG(multipart/x-mixed-replace) 而不是 WebSocket，是 v0.1 的刻意取舍：
//! 浏览器 <img> 原生就吃这个格式，平板端不用装 App、不用写解码 JS。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::{Config, FrameBus};

const MAX_HEADER: usize = 8 * 1024;

pub fn serve(bus: Arc<FrameBus>, cfg: Config) -> Result<(), String> {
    let addr = format!("{}:{}", cfg.bind, cfg.port);
    let listener = TcpListener::bind(&addr).map_err(|e| format!("绑定 {addr} 失败: {e}"))?;
    println!("[server] 已就绪: http://{addr}/");
    println!(
        "[server] USB 用法: 主机上执行 adb reverse tcp:{p} tcp:{p}，平板浏览器打开 http://127.0.0.1:{p}/",
        p = cfg.port
    );
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let bus = bus.clone();
                let cfg = cfg.clone();
                thread::spawn(move || {
                    if let Err(e) = handle(stream, bus, cfg) {
                        let msg = e.to_string();
                        if !msg.contains("10054") && !msg.contains("Broken") {
                            eprintln!("[server] 连接结束: {msg}");
                        }
                    }
                });
            }
            Err(e) => eprintln!("[server] accept 失败: {e}"),
        }
    }
    Ok(())
}

struct Request {
    path: String,
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > MAX_HEADER {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let first = text.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let _method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/").to_string();
    Ok(Request { path })
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn handle(mut stream: TcpStream, bus: Arc<FrameBus>, cfg: Config) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    let req = read_request(&mut stream)?;
    match req.path.as_str() {
        "/" | "/index.html" => {
            write_response(&mut stream, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes())
        }
        "/info" => {
            let body = info_json(&bus, &cfg);
            write_response(&mut stream, 200, "application/json; charset=utf-8", body.as_bytes())
        }
        "/healthz" => write_response(&mut stream, 200, "text/plain; charset=utf-8", b"ok"),
        "/snapshot.jpg" => match bus.latest() {
            Some(frame) => write_response(&mut stream, 200, "image/jpeg", &frame.data),
            None => write_response(
                &mut stream,
                503,
                "text/plain; charset=utf-8",
                "还没抓到帧".as_bytes(),
            ),
        },
        "/mjpeg" => stream_mjpeg(&mut stream, bus),
        _ => write_response(&mut stream, 404, "text/plain; charset=utf-8", b"not found"),
    }
}

fn info_json(bus: &FrameBus, cfg: &Config) -> String {
    let (w, h, seq) = match bus.latest() {
        Some(f) => (f.width, f.height, f.seq),
        None => (0, 0, 0),
    };
    format!(
        "{{\"ok\":true,\"mode\":\"mjpeg\",\"width\":{w},\"height\":{h},\"seq\":{seq},\"fps\":{:.1},\"quality\":{},\"port\":{}}}",
        bus.measure_fps(),
        cfg.quality,
        cfg.port
    )
}

fn stream_mjpeg(stream: &mut TcpStream, bus: Arc<FrameBus>) -> std::io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.write_all(
        b"HTTP/1.1 200 OK\r\n\
Content-Type: multipart/x-mixed-replace; boundary=linkscreen\r\n\
Cache-Control: no-store, no-cache, must-revalidate\r\n\
Pragma: no-cache\r\n\
Connection: close\r\n\r\n",
    )?;
    let mut last_seq = 0u64;
    loop {
        let Some(frame) = bus.wait_newer(last_seq, Duration::from_secs(5)) else {
            continue;
        };
        last_seq = frame.seq;
        let head = format!(
            "--linkscreen\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nX-Seq: {}\r\n\r\n",
            frame.data.len(),
            frame.seq
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(&frame.data)?;
        stream.write_all(b"\r\n")?;
        stream.flush()?;
    }
}

const INDEX_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>LinkScreen</title>
<style>
  :root { color-scheme: dark; }
  html, body { margin:0; padding:0; background:#000; height:100%; overflow:hidden; }
  #wrap { position:fixed; inset:0; display:flex; align-items:center; justify-content:center; }
  #screen { max-width:100%; max-height:100%; width:auto; height:auto; image-rendering:auto;
            -webkit-user-select:none; user-select:none; -webkit-touch-callout:none; touch-action:none; }
  #hud { position:fixed; left:8px; bottom:8px; font:12px/1.5 -apple-system,"PingFang SC",sans-serif;
         color:#8ab4f8; background:rgba(0,0,0,.45); padding:4px 8px; border-radius:6px;
         pointer-events:none; opacity:.9; }
  #hud.warn { color:#f8b48a; }
</style>
</head>
<body>
<div id="wrap"><img id="screen" alt="第二屏" src="/mjpeg"></div>
<div id="hud">连接中…</div>
<script>
var img = document.getElementById('screen');
var hud = document.getElementById('hud');
var port = location.port || '80';

img.addEventListener('error', function () {
  hud.textContent = '掉线，重连中…';
  hud.className = 'warn';
  setTimeout(function () { img.src = '/mjpeg?t=' + Date.now(); }, 1500);
});

img.addEventListener('click', function () {
  var el = document.documentElement;
  if (document.fullscreenElement) {
    document.exitFullscreen && document.exitFullscreen();
  } else if (el.requestFullscreen) {
    el.requestFullscreen();
  }
});

function poll() {
  fetch('/info', { cache: 'no-store' }).then(function (r) { return r.json(); }).then(function (j) {
    if (!j.width) { hud.textContent = '等待主机抓帧…'; return; }
    hud.className = '';
    hud.textContent = j.width + 'x' + j.height + ' · ' + j.fps + 'fps · q' + j.quality + ' · :' + j.port;
  }).catch(function () {
    hud.textContent = '主机未响应';
    hud.className = 'warn';
  }).then(function () { setTimeout(poll, 2000); });
}
poll();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_page_embedded() {
        assert!(INDEX_HTML.contains("multipart") || INDEX_HTML.contains("/mjpeg"));
        assert!(INDEX_HTML.contains("viewport"));
    }

    #[test]
    fn info_json_shape() {
        let bus = FrameBus::new();
        let cfg = Config::default();
        let s = info_json(&bus, &cfg);
        assert!(s.starts_with('{'));
        assert!(s.contains("\"mode\":\"mjpeg\""));
        assert!(s.contains("\"port\":8765"));
    }
}
