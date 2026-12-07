# ClockCap 项目说明

- `src/` 是 Rust 硬件控制与恢复的实现，`desktop/` 是使用 CLI JSON 的 WPF 前端。设备能力、配置读回和恢复记录的规则放在 Rust 层。
- 修改 CPU 或 GPU 恢复时，保留锁内身份核对、硬件读回与旧记录兼容。实机写入必须符合当前对话授权。GPU 写入准入与实测基线见 [兼容表](docs/gpu-compatibility.md)。
- 显卡百分比参考来自选中设备的曲线平台。外部曲线冲突或检查不可用时，Rust 层应阻止显卡写入。曲线检查后应在写入前再次核对偏移。
- 从仓库根目录执行下列验证。桌面构建、权限与排障见 [桌面说明](docs/desktop.md)。

```powershell
cargo fmt --check
cargo check --all-targets --target x86_64-pc-windows-msvc
cargo clippy --all-targets --target x86_64-pc-windows-msvc -- -D warnings
cargo test --target x86_64-pc-windows-msvc
.\desktop\build.ps1
```
