# ClockCap

ClockCap 是面向 Windows 的硬件时钟工具。当前提供硬件探针、CPU 电源方案限频与恢复，以及已验证 RTX 3090 的整卡图形时钟负偏移。

## Windows 桌面界面

从 [GitHub Releases](https://github.com/wynleywu/clockcap/releases) 下载 Windows x64 ZIP，解压后运行 `ClockCap.Desktop.exe`。也可以在仓库根目录从源码构建。

```powershell
.\desktop\build.ps1
.\target\desktop\ClockCap.Desktop.exe
```

构建使用 Windows x64 的系统 .NET Framework 编译器及 Rust MSVC 工具链。运行时把 `ClockCap.Desktop.exe` 和 `clockcap.exe` 保持在同一目录。桌面窗口可直接查看 CPU、GPU 和读回状态。CPU 限频与 RTX 3090 写入需用同一 Windows 账户以管理员身份启动桌面程序。

首页提供 80–100% 滑条及启动、关闭与恢复入口。CPU 按参考频率设置上限。显卡按读取到的曲线平台换算降幅，检测到外部曲线冲突或无法确认时会停用显卡写入，CPU 可单独操作。高级设置提供 CPU MHz 上限、显卡负偏移和 UUID 查询。[桌面构建与排障](docs/desktop.md) · [GPU 兼容表](docs/gpu-compatibility.md)

桌面卡片显示 NVIDIA 显卡核心温度，以及受支持 Intel 处理器的封装温度。其他 CPU 和 AMD、Intel 显卡可通过内嵌的 LibreHardwareMonitorLib 读取温度。[CPU 温度设置](docs/desktop.md#cpu-封装温度) · [LHM 温度](docs/desktop.md#librehardwaremonitor-温度)

## 运行

在 Windows x64 上使用 Rust MSVC 工具链。

```powershell
cargo run -- probe
```

探针列出 Windows 当前会话的显示适配器名称，读取 Windows 电源管理接口报告的 CPU 频率，并优先通过系统 NVML 枚举 NVIDIA GPU 的 UUID、驱动版本和核心、显存时钟。NVML 不可用时回退到 Windows 系统目录中的 `nvidia-smi.exe`。显示适配器按名称去重，NVIDIA 遥测按 GPU 枚举。两处可能同时显示同一型号。显存读数采用驱动报告的 MHz。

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

偏移适用于整卡的图形时钟曲线，实际负载频率由驱动动态调节。首版开放 RTX 3090、Windows x64、驱动 610.88。应用时要求 P0–P15 的现有偏移一致，并在写入前记录原值。写入和写入式恢复均检查外部曲线并重新核对当前偏移。驱动变化或检测到外部调整时，已有恢复记录会保留。在同一次调节期间请使用单一显卡调校工具。

有待恢复记录时，`gpu offset status` 显示保存的原值、请求值、当前可读偏移和恢复状态。如果驱动重载后显卡已进入另一状态，且确认要保留当前硬件设置，可执行以下命令结束对应 UUID 的恢复记录。该命令仅清理记录并保留当前硬件设置，即使 NVML 无法读取设备也可使用。

```powershell
cargo run -- gpu offset dismiss $gpuUuid --confirm
```

RTX 3090 CLI 实测读回 −50 → −100 → −50 MHz，测试结束后恢复到原本的 0 MHz。硬上限与偏移的状态分别见 [GPU 兼容表](docs/gpu-compatibility.md)。

Rust 库的 `cpu_policy` 和 `gpu_offset` 接口返回结构化的状态、应用与恢复结果。CLI 使用同一套结果渲染文字。

新 GPU 恢复记录按 UUID 保存在当前 Windows 账户的 ClockCap 数据目录，并带有用于条件恢复的记录 ID。每张卡只查询、恢复和结束自己的记录。已有的单文件记录仍可通过 CLI 按 UUID 处理。有待恢复设置时，使用创建该记录的版本或更新版本处理。

## 状态 JSON

```powershell
cargo run -- cpu status --json
cargo run -- gpu offset status $gpuUuid --json
cargo run -- probe --json
cargo run -- dashboard --json
```

命令在标准输出返回一个 JSON 对象，`schema_version` 当前为 `1`。CPU 返回活动方案、按频率类别排列的 AC/DC 设置，以及待恢复信息。GPU 返回设备、驱动、按 P0–P15 排列的 MHz 偏移及恢复状态。没有记录时 `recovery` 为 `null`。设备读回失败时错误会写进 JSON；如果仍能显示待恢复记录，命令返回成功，否则退出码为 1。其他运行错误也返回 JSON 和退出码 1。

WPF 通过 CLI 使用仪表盘 JSON。单独的 `gpu offset status` 描述偏移与恢复记录。判断外部曲线时，读取仪表盘的 `gpu_curve` 字段。[GPU 恢复冲突交互规格](docs/gpu-recovery-ui.md)

## 验证

```powershell
cargo fmt --check
cargo check --all-targets --target x86_64-pc-windows-msvc
cargo clippy --all-targets --target x86_64-pc-windows-msvc -- -D warnings
cargo test --target x86_64-pc-windows-msvc
.\desktop\build.ps1
```

## 许可证

ClockCap 采用 [Apache License 2.0](LICENSE)。
