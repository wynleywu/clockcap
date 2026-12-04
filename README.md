# ClockCap

ClockCap 是面向 Windows 的 CPU 与 GPU 核心限频工具。当前原型提供硬件探针和 CPU 电源方案限频与恢复。

## 运行

在 Windows x64 上使用 Rust MSVC 工具链。

```powershell
cargo run -- probe
```

探针列出 Windows 当前会话的显示适配器名称，读取 Windows 电源管理接口报告的 CPU 频率，并通过 Windows 系统目录中的 `nvidia-smi.exe` 查询 NVIDIA GPU 的驱动版本和核心、显存时钟。显示适配器按名称去重，NVIDIA 遥测按 GPU 枚举。两处可能同时显示同一型号。显存读数采用驱动报告的 MHz。

CPU 读数是 Windows 电源管理值，可能和任务管理器或核心有效频率不同。缺少 NVIDIA 工具、驱动或可用时钟时，探针仍会报告其他来源可读取的结果。GPU 当前只提供监测。

## CPU 限频

`cpu status` 只读显示当前电源方案的 AC/DC 频率策略。执行 `cpu apply` 会复制并激活一个临时方案，在 Windows 暴露的频率类别上设置 MHz 上限，并查看配置读回。执行 `cpu restore` 会恢复原方案或保留用户随后选用的方案，然后清理 ClockCap 的临时方案。使用同一 Windows 账户执行应用和恢复，电源策略要求提升权限时使用管理员终端。

```powershell
cargo run -- cpu status
cargo run -- cpu apply 2500
cargo run -- cpu restore
```

配置读回和负载下实际 MHz 分别验证。当前写入与恢复流程经过模拟测试，实机仅验证了只读路径。

## 验证

```powershell
cargo fmt --check
cargo check --all-targets --target x86_64-pc-windows-msvc
cargo test --target x86_64-pc-windows-msvc
```
