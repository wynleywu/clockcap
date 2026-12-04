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

百分比形式需要显式提供参考频率。以下示例把 3700 MHz 的 70% 换算为 2590 MHz，再走同一套应用、读回与恢复流程。

```powershell
cargo run -- cpu apply '70%' --base-mhz 3700
cargo run -- cpu restore
```

百分比接受 1–100 的整数，结果向下取整到 MHz。参考值和计算结果须在 100–64000 MHz 范围内。100% 仍会设置为参考频率，恢复原方案使用 `cpu restore`。

配置读回和负载下的频率单独验证。

### 实机记录

2026-12-04，在 Windows x64 的 Intel Core i9-10900K 上，以同一个持续 CPU 负载比较三个阶段。每个阶段采集四个 1 秒样本，表中为 Windows 性能计数器中位数。

| 阶段 | AC/DC 策略读回 | Processor Frequency | % Processor Performance | CPU 占用 |
| --- | --- | ---: | ---: | ---: |
| 原平衡方案 | 无显式上限 | 3696 MHz | 131.98% | 100% |
| 应用临时方案 | 两类均为 2000 MHz | 1997 MHz | 54.00% | 100% |
| 恢复原平衡方案 | 无显式上限 | 3696 MHz | 132.00% | 100% |

恢复后原方案 GUID 与设置读回一致，ClockCap 临时方案和恢复记录已清理。此记录覆盖该台式机和本次负载。AC/DC 两项均读回，实机负载在接电状态完成。

## RTX 3090 的 GPU 调节接口

在驱动 610.88 的 RTX 3090 上，NVML 的 `nvmlDeviceGetClockOffsets` 可读回 P0、P2、P8 图形时钟偏移，实测均为 0 MHz，驱动返回的偏移范围均为 −1000 至 +1000 MHz。DLL 导出了对应的写入函数，写入及还原仍需实测。偏移作用于性能状态的时钟曲线。硬上限功能仍缺少已确认的锁频上下限读回接口，因此 ClockCap 的 GPU 入口保持只读。 [NVML 查询](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html) · [NVML 控制](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html)

## 验证

```powershell
cargo fmt --check
cargo check --all-targets --target x86_64-pc-windows-msvc
cargo test --target x86_64-pc-windows-msvc
```

## 许可证

ClockCap 采用 [Apache License 2.0](LICENSE)。
