# ClockCap

ClockCap 是面向 Windows 的 CPU 与 GPU 核心限频工具。当前原型提供只读硬件探针。

## 运行

在 Windows x64 上使用 Rust MSVC 工具链。

```powershell
cargo run -- probe
```

探针列出 Windows 当前会话的显示适配器名称，读取 Windows 电源管理接口报告的 CPU 频率，并通过 Windows 系统目录中的 `nvidia-smi.exe` 查询 NVIDIA GPU 的驱动版本和核心、显存时钟。显示适配器按名称去重，NVIDIA 遥测按 GPU 枚举。两处可能同时显示同一型号。显存读数采用驱动报告的 MHz。

CPU 读数是 Windows 电源管理值，可能和任务管理器或核心有效频率不同。缺少 NVIDIA 工具、驱动或可用时钟时，探针仍会报告其他来源可读取的结果。目前仅验证了 NVIDIA 遥测，后续会单独验证限频与恢复。

## 验证

```powershell
cargo fmt --check
cargo check --all-targets --target x86_64-pc-windows-msvc
cargo test --target x86_64-pc-windows-msvc
```
