# LinkScreen

把 **Windows 笔记本** 上的一块显示器（含虚拟显示器）通过 **USB** 投到 **安卓平板**，当第二块屏幕用。

自写主机端，Code 全在 GitHub Actions 上编译，产物是单个 `linkscreen.exe`，平板端只用浏览器，不装 App。

```
[Windows]                                        [Android 平板]
Virtual-Display-Driver（第三方 MIT，见下文）            Chrome / Edge
      │  (Windows 把它当成真显示器)                        ▲
      ▼                                                    │ HTTP(MJPEG)
linkscreen.exe  ── GDI 抓帧 → JPEG → 内置 HTTP 服务 ───────┘
                        ▲
                        └── adb reverse tcp:8765 tcp:8765（USB 数据线）
```

## 为什么需要第三方「虚拟显示器驱动」

Windows 没有内置办法凭空多出一块能被拖窗口的显示器，必须有一个 IDD（Indirect Display Driver）。而自写驱动要能被 Win10/11 加载，得走 EV 证书 + 微软认证签名，或开 `testsigning`（等于关 Secure Boot）。

所以本项目只在**驱动这一层**复用现成开源件：[VirtualDrivers/Virtual-Display-Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)（MIT，README 对照表标注 x64 `Signed ✅`）。**其余全部自写**：抓帧、编码、传输、服务、前端页面。

> ⚠️ 该驱动的已知坑（官方 README 明确写了）：**升级显卡/芯片组驱动前先卸载 VDD**，否则可能开机黑屏；黑屏时进安全模式在「显示适配器」里卸载即可恢复。

## 快速开始

1. 装虚拟显示器（要先有「多出来的一块屏」才能扩展）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\install-vdd.ps1
   ```
   或手动：`winget install --id VirtualDrivers.Virtual-Display-Driver -e`，装完打开 *Virtual Driver Control* → Install。

2. 看 Windows 现在认了哪些屏：
   ```powershell
   .\linkscreen.exe --list
   ```

3. 先验证能不能抓到目标屏（会在当前目录写 `snapshot.jpg`）：
   ```powershell
   .\linkscreen.exe --diag --monitor 1
   ```

4. USB 起服务：
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\start-usb.ps1 -MaxWidth 1920
   ```
   脚本会自动找 adb、执行 `adb reverse tcp:8765 tcp:8765`、启动 exe。
   然后在平板浏览器打开 **http://127.0.0.1:8765/**，点一下画面进入全屏。

前提前提：平板要开 **开发者选项 → USB 调试**，插线后允许「USB 调试授权」。没 adb 也可以退化成同一局域网访问 `http://<主机IP>:8765/`（不加密，别在公共网络用）。

## 参数

| 参数 | 说明 |
|---|---|
| `--list` | 列出所有显示器（序号/尺寸/位置/是否主屏/设备名） |
| `--diag` | 抓一帧存 `snapshot.jpg`，打印抓帧+编码耗时 |
| `--monitor <N>` | 指定显示器序号，默认自动选**非主屏**那块 |
| `--port <N>` | HTTP 端口，默认 8765 |
| `--bind <addr>` | 监听地址，默认 `127.0.0.1`；用 adb reverse 时不要改 |
| `--fps <N>` | 目标帧率，默认 20（1..120） |
| `--quality <1-100>` | JPEG 质量，默认 65 |
| `--max-width <N>` | 缩放到最大宽度，比如 1920 能明显省带宽 |

接口：`/`（页面）、`/mjpeg`（流）、`/snapshot.jpg`、`/info`（JSON 状态）、`/healthz`

## 自己编译

不需要本地环境，推 tag 或手动触发 Actions 即可：

```bash
git tag v0.1.0 && git push origin v0.1.0   # 产物进 Release
```

或本地（需要 Rust + MSVC）：
```bash
cd host && cargo build --release   # host/target/release/linkscreen.exe
```

## 路线图

- [x] **v0.1** GDI 抓帧 + JPEG + MJPEG + 浏览器全屏 —— 打通链路
- [ ] **v0.2** DXGI Desktop Duplication + Media Foundation H.264 硬编 + WebSocket + WebCodecs 解码（延迟/带宽大幅改善）
- [ ] **v0.3** 触控回传（SendInput：移动/点击/拖动/滚轮），平板当成真的第二块屏操作
- [ ] **v0.4** 原生安卓客户端（MediaCodec 硬解）、一键安装器、开机自启

## 已知限制（v0.1）

- **只有画面，没有输入回传**：你现在能在平板上看到扩展桌面，但没法在平板上点它。触控在 v0.3。
- MJPEG 压缩率低：2K 屏建议 `--max-width 1920 --quality 60 --fps 20`，USB 2.0 也够；想要顺滑请等 v0.2 的 H.264。
- 抓帧走 GDI：能抓到桌面合成结果，但**独占全屏的 D3D 游戏/部分硬件覆盖层可能抓成黑屏**（v0.2 换 Desktop Duplication 后解决）。
- 只支持 Windows 主机 + 浏览器客户端；macOS/Linux 主机不在计划内。
- exe 未签名，首次运行 SmartScreen 会拦一下，选「更多信息 → 仍要运行」。

## 许可

MIT。虚拟显示器驱动是第三方 MIT 项目，遵循其自身许可证与免责声明。
