# ClockCap

ClockCap 是面向 Windows 的硬件时钟工具。当前提供硬件探针、CPU 电源方案限频与恢复，以及已验证 RTX 3090 的整卡图形时钟负偏移。

## 运行

在 Windows x64 上使用 Rust MSVC 工具链。

```powershell
cargo run -- probe
```

探针列出 Windows 当前会话的显示适配器名称，读取 Windows 电源管理接口报告的 CPU 频率，并通过 Windows 系统目录中的 `nvidia-smi.exe` 查询 NVIDIA GPU 的驱动版本和核心、显存时钟。显示适配器按名称去重，NVIDIA 遥测按 GPU 枚举。两处可能同时显示同一型号。显存读数采用驱动报告的 MHz。

CPU 读数是 Windows 电源管理值，可能和任务管理器或核心有效频率不同。缺少 NVIDIA 工具、驱动或可用时钟时，探针仍会报告其他来源可读取的结果。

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

同机复测了 `60% --base-mhz 3700`。工具换算为 2220 MHz，两类 AC/DC 设置均读回 2220 MHz。在同一满载下，Processor Frequency 中位数为 3696 → 2197 → 3696 MHz，% Processor Performance 中位数为 131.84% → 59.00% → 132.00%。原平衡方案已恢复。

## GPU 图形时钟负偏移

用 `clockcap probe` 找到目标显卡 UUID，填入下例的 `$gpuUuid`。查询使用普通终端，应用与恢复使用同一个 Windows 账户的管理员终端。

```powershell
cargo run -- gpu offset status $gpuUuid
cargo run -- gpu offset apply $gpuUuid -100
cargo run -- gpu offset restore $gpuUuid
```

偏移适用于整卡的图形时钟曲线，实际负载频率由驱动动态调节。首版开放 RTX 3090、Windows x64、驱动 610.88，应用时要求 P0–P15 的现有偏移一致，并在写入前记录原值。恢复只在驱动与设备吻合且当前偏移仍为本次写入值时写回原值。如果外部调校工具已经更改偏移，恢复记录会保留。在同一次调节期间请关闭其他显卡调校工具。

有待恢复记录时，`gpu offset status` 显示保存的原值、请求值、当前可读偏移和恢复状态。如果驱动重载后显卡已进入另一状态，且确认要保留当前硬件设置，可执行以下命令结束对应 UUID 的恢复记录。该命令仅清理记录并保留当前硬件设置，即使 NVML 无法读取设备也可使用。

```powershell
cargo run -- gpu offset dismiss $gpuUuid --confirm
```

RTX 3090 CLI 实测读回 −50 → −100 → −50 MHz，测试结束后恢复到原本的 0 MHz。硬上限与偏移的状态分别见 [GPU 兼容表](docs/gpu-compatibility.md)。

Rust 库的 `cpu_policy` 和 `gpu_offset` 接口返回结构化的状态、应用与恢复结果。CLI 使用同一套结果渲染文字。

## 验证

```powershell
cargo fmt --check
cargo check --all-targets --target x86_64-pc-windows-msvc
cargo test --target x86_64-pc-windows-msvc
```

## 许可证

ClockCap 采用 [Apache License 2.0](LICENSE)。
