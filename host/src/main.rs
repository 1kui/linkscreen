//! LinkScreen —— 把 Windows 上的某块显示器（含虚拟显示器）通过 USB 投到安卓平板。
//!
//! v0.1 管线：GDI 抓帧 -> JPEG -> MJPEG over HTTP -> 平板浏览器 <img>
//! 设计取舍：v0.1 故意不用 DXGI/硬件编码，先把「抓得到虚拟屏 + USB 传得通 + 浏览器能显示」
//! 这条链路打通；v0.2 再换 Desktop Duplication + Media Foundation H.264。

mod capture;
mod display;
mod encode;
mod server;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// 一帧已编码好的画面。
pub struct SharedFrame {
    pub seq: u64,
    pub width: u16,
    pub height: u16,
    pub data: Arc<Vec<u8>>,
}

/// 帧总线：抓帧线程往里塞最新帧，HTTP 线程各自取。
pub struct FrameBus {
    slot: Mutex<Option<Arc<SharedFrame>>>,
    cv: Condvar,
    published: AtomicU64,
    rate: Mutex<(Instant, u64)>,
}

impl FrameBus {
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(None),
            cv: Condvar::new(),
            published: AtomicU64::new(0),
            rate: Mutex::new((Instant::now(), 0)),
        }
    }

    pub fn publish(&self, frame: Arc<SharedFrame>) {
        {
            let mut slot = self.slot.lock().unwrap();
            *slot = Some(frame);
        }
        self.published.fetch_add(1, Ordering::Relaxed);
        self.cv.notify_all();
    }

    pub fn latest(&self) -> Option<Arc<SharedFrame>> {
        self.slot.lock().unwrap().clone()
    }

    /// 阻塞到出现比 `last_seq` 更新的帧，或超时。
    pub fn wait_newer(&self, last_seq: u64, timeout: Duration) -> Option<Arc<SharedFrame>> {
        let mut slot = self.slot.lock().unwrap();
        loop {
            if let Some(f) = slot.as_ref() {
                if f.seq > last_seq {
                    return Some(f.clone());
                }
            }
            let (guard, wait_res) = self.cv.wait_timeout(slot, timeout).unwrap();
            slot = guard;
            if wait_res.timed_out() {
                return slot.as_ref().filter(|f| f.seq > last_seq).cloned();
            }
        }
    }

    pub fn total_published(&self) -> u64 {
        self.published.load(Ordering::Relaxed)
    }

    /// 粗略估计发布速率（fps）。
    pub fn measure_fps(&self) -> f32 {
        let mut guard = self.rate.lock().unwrap();
        let (since, count) = *guard;
        let dt = since.elapsed().as_secs_f32();
        if dt < 1.0 {
            return 0.0;
        }
        let now_total = self.total_published();
        let fps = (now_total.saturating_sub(count)) as f32 / dt;
        *guard = (Instant::now(), now_total);
        (fps * 10.0).round() / 10.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Run,
    List,
    Diag,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub mode: Mode,
    pub bind: String,
    pub port: u16,
    pub fps: u32,
    pub quality: u8,
    pub max_width: Option<u32>,
    pub monitor: Option<usize>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Run,
            bind: "127.0.0.1".to_string(),
            port: 8765,
            fps: 20,
            quality: 65,
            max_width: None,
            monitor: None,
        }
    }
}

pub const HELP: &str = "\
LinkScreen v0.1 —— USB 副屏（Windows 主机 -> 安卓平板浏览器）

用法:
  linkscreen                      启动服务并开始投屏（默认选非主屏那块）
  linkscreen --list               列出所有显示器（含 VDD 虚拟屏）
  linkscreen --diag               抓一帧存 snapshot.jpg，验证能不能抓到目标屏

参数:
  --monitor <N>      指定显示器序号（见 --list）
  --port <N>         HTTP 端口，默认 8765
  --bind <addr>      监听地址，默认 127.0.0.1（用 adb reverse 时不要改）
  --fps <N>          目标帧率，默认 20
  --quality <1-100>  JPEG 质量，默认 65
  --max-width <N>    缩放到指定最大宽度（省带宽，推荐 1920）
  --list / --diag / --help
";

fn next_val<I: Iterator<Item = String>>(it: &mut I, flag: &str) -> Result<String, String> {
    it.next().ok_or_else(|| format!("{flag} 后面缺少取值"))
}

fn parse_num<T: std::str::FromStr>(raw: String, flag: &str) -> Result<T, String> {
    raw.parse::<T>()
        .map_err(|_| format!("{flag} 的取值不合法: {raw}"))
}

pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Config, String> {
    let mut cfg = Config::default();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--list" => cfg.mode = Mode::List,
            "--diag" => cfg.mode = Mode::Diag,
            "--help" | "-h" => return Err(HELP.to_string()),
            "--port" => cfg.port = parse_num(next_val(&mut it, "--port")?, "--port")?,
            "--bind" => cfg.bind = next_val(&mut it, "--bind")?,
            "--fps" => cfg.fps = parse_num(next_val(&mut it, "--fps")?, "--fps")?,
            "--quality" => cfg.quality = parse_num(next_val(&mut it, "--quality")?, "--quality")?,
            "--max-width" => {
                cfg.max_width = Some(parse_num(next_val(&mut it, "--max-width")?, "--max-width")?)
            }
            "--monitor" => {
                cfg.monitor = Some(parse_num(next_val(&mut it, "--monitor")?, "--monitor")?)
            }
            other => return Err(format!("未知参数: {other}\n\n{HELP}")),
        }
    }
    if cfg.fps == 0 || cfg.fps > 120 {
        return Err("--fps 必须在 1..120 之间".to_string());
    }
    if cfg.quality == 0 || cfg.quality > 100 {
        return Err("--quality 必须在 1..100 之间".to_string());
    }
    Ok(cfg)
}

fn print_monitors(monitors: &[display::Monitor]) {
    println!("序号  尺寸        位置        主屏  设备名");
    for m in monitors {
        println!(
            "{:<5} {:<11} {:<11} {:<5} {}",
            m.index,
            format!("{}x{}", m.width, m.height),
            format!("{},{}", m.left, m.top),
            if m.primary { "是" } else { "否" },
            m.device
        );
    }
    println!("\n提示：VDD 虚拟显示器通常不是主屏，且分辨率是你配的那块。");
}

fn pick_monitor(monitors: &[display::Monitor], want: Option<usize>) -> Result<display::Monitor, String> {
    if let Some(idx) = want {
        return monitors
            .get(idx)
            .cloned()
            .ok_or_else(|| format!("--monitor {idx} 超出范围，共 {} 块显示器", monitors.len()));
    }
    if let Some(m) = monitors.iter().find(|m| !m.primary) {
        return Ok(m.clone());
    }
    monitors
        .first()
        .cloned()
        .ok_or_else(|| "没有可用显示器".to_string())
}

fn diag(mon: &display::Monitor, cfg: &Config) -> Result<(), String> {
    let mut cap = capture::Capturer::new(mon.left, mon.top, mon.width, mon.height)
        .map_err(|e| format!("初始化抓帧失败: {e}"))?;
    let t0 = Instant::now();
    let raw = cap.grab().map_err(|e| format!("抓帧失败: {e}"))?;
    let grabbed = t0.elapsed();
    let t1 = Instant::now();
    let jpg = encode::encode_bgra(raw, mon.width as u16, mon.height as u16, cfg.quality)?;
    let encoded = t1.elapsed();
    let path = std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("snapshot.jpg");
    std::fs::write(&path, &jpg).map_err(|e| format!("写 {} 失败: {e}", path.display()))?;
    println!(
        "[diag] 抓到 {}x{}，抓帧 {:?}，编码 {:?}，JPEG {} 字节",
        mon.width,
        mon.height,
        grabbed,
        encoded,
        jpg.len()
    );
    println!("[diag] 已保存: {}", path.display());
    Ok(())
}

fn target_size(src_w: u32, src_h: u32, max_width: Option<u32>) -> (u32, u32) {
    match max_width {
        Some(maxw) if maxw > 0 && src_w > maxw => {
            let scale = maxw as f32 / src_w as f32;
            let h = ((src_h as f32) * scale).round() as u32;
            (maxw, h.max(1))
        }
        _ => (src_w, src_h),
    }
}

#[allow(unused_assignments)]
fn capture_loop(mon: display::Monitor, cfg: Config, bus: Arc<FrameBus>) {
    let mut cap = match capture::Capturer::new(mon.left, mon.top, mon.width, mon.height) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[capture] 初始化失败: {e}");
            return;
        }
    };
    let src_w = mon.width as u32;
    let src_h = mon.height as u32;
    let (tw, th) = target_size(src_w, src_h, cfg.max_width);
    println!("[link] 输出分辨率 {tw}x{th}，目标 {}/s", cfg.fps);
    let frame_gap = Duration::from_millis(1000 / cfg.fps.max(1) as u64);
    let mut seq = 0u64;
    let mut scaled: Vec<u8> = Vec::new();
    loop {
        let started = Instant::now();
        match cap.grab() {
            Ok(raw) => {
                let pixels: &[u8] = if (tw, th) == (src_w, src_h) {
                    raw
                } else {
                    scaled = capture::scale_bgra(raw, src_w, src_h, tw, th);
                    &scaled
                };
                match encode::encode_bgra(pixels, tw as u16, th as u16, cfg.quality) {
                    Ok(jpg) => {
                        seq += 1;
                        bus.publish(Arc::new(SharedFrame {
                            seq,
                            width: tw as u16,
                            height: th as u16,
                            data: Arc::new(jpg),
                        }));
                    }
                    Err(e) => eprintln!("[encode] {e}"),
                }
            }
            Err(e) => {
                eprintln!("[capture] {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
        let spent = started.elapsed();
        if spent < frame_gap {
            thread::sleep(frame_gap - spent);
        }
    }
}

fn run(cfg: Config) -> Result<(), String> {
    let monitors = display::list();
    if monitors.is_empty() {
        return Err("没有枚举到任何显示器".to_string());
    }
    if cfg.mode == Mode::List {
        print_monitors(&monitors);
        return Ok(());
    }
    let mon = pick_monitor(&monitors, cfg.monitor)?;
    println!(
        "[link] 目标显示器 #{} {}x{} @({},{}) 主屏={} 设备={}",
        mon.index, mon.width, mon.height, mon.left, mon.top, mon.primary, mon.device
    );
    if cfg.mode == Mode::Diag {
        return diag(&mon, &cfg);
    }
    let bus = Arc::new(FrameBus::new());
    {
        let bus = bus.clone();
        let mon = mon.clone();
        let cfg = cfg.clone();
        thread::spawn(move || capture_loop(mon, cfg, bus));
    }
    server::serve(bus, cfg)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse_args(args) {
        Ok(c) => c,
        Err(msg) => {
            println!("{msg}");
            return;
        }
    };
    if let Err(e) = run(cfg) {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn defaults_are_sane() {
        let cfg = parse_args(args(&[])).unwrap();
        assert_eq!(cfg.port, 8765);
        assert_eq!(cfg.fps, 20);
        assert_eq!(cfg.quality, 65);
        assert_eq!(cfg.mode, Mode::Run);
        assert_eq!(cfg.bind, "127.0.0.1");
    }

    #[test]
    fn parses_flags() {
        let cfg = parse_args(args(&["--port", "9000", "--fps", "30", "--max-width", "1920", "--monitor", "1", "--diag"])).unwrap();
        assert_eq!(cfg.port, 9000);
        assert_eq!(cfg.fps, 30);
        assert_eq!(cfg.max_width, Some(1920));
        assert_eq!(cfg.monitor, Some(1));
        assert_eq!(cfg.mode, Mode::Diag);
    }

    #[test]
    fn rejects_bad_values() {
        assert!(parse_args(args(&["--fps", "0"])).is_err());
        assert!(parse_args(args(&["--quality", "101"])).is_err());
        assert!(parse_args(args(&["--port"])).is_err());
        assert!(parse_args(args(&["--nope"])).is_err());
    }

    #[test]
    fn target_size_keeps_aspect() {
        assert_eq!(target_size(2560, 1600, None), (2560, 1600));
        assert_eq!(target_size(2560, 1600, Some(1920)), (1920, 1200));
        assert_eq!(target_size(1280, 800, Some(1920)), (1280, 800));
        assert_eq!(target_size(2560, 1600, Some(0)), (2560, 1600));
    }
}
