# Windows 桌面构建与排障

## 构建和运行

在仓库根目录运行以下 PowerShell 命令。

```powershell
.\desktop\build.ps1
.\target\desktop\ClockCap.exe
```

需要 Windows x64、系统 .NET Framework x64 C# 编译器，以及 Rust 的 `x86_64-pc-windows-msvc` 工具链。构建目录默认是 `target/desktop`，可用 `-OutputDirectory` 指定其他目录。构建脚本会从 `Cargo.toml` 同步版本号，并将 `clockcap.exe`、`ClockCap.Lhm.exe` 及其依赖内嵌进单一 `ClockCap.exe`（嵌入 `requireAdministrator` 清单，双击默认以管理员权限运行）。首次运行时按 SHA-256 自动释放核心引擎至 `%LOCALAPPDATA%\ClockCap\bin\<hash>\clockcap.exe` 并自动清理旧版本缓存。

可选代码签名支持通过 `-SignThumbprint` 或 `-SignPfxPath` / `-SignPfxPassword` 参数依次签名内嵌引擎、`ClockCap.Lhm.exe` 与外层 `ClockCap.exe`。推送 `v*` 标签时，`.github/workflows/release.yml` 会校验标签与 `Cargo.toml` 版本一致、运行 Rust 全套验证并自动发布 `ClockCap.exe` 与 `SHA256SUMS.txt` 到 GitHub Releases。

## 托盘驻留、开机自启与自动更新

- **隐藏到托盘（默认开启）**：关闭窗口时隐藏到系统托盘图标而非退出；单击/双击托盘图标或再次启动 `ClockCap.exe` 会唤醒已有实例，右键托盘菜单提供「显示 ClockCap」和「退出」。可在高级设置中关闭。
- **开机自启**：在高级设置开启后，通过 Windows 任务计划程序创建 `ClockCap` 登录任务（`RunLevel=HighestAvailable`，允许电池供电运行，带 `--autostart` 参数），开机免 UAC 弹窗静默启动；若同时开启隐藏到托盘，则直接驻留托盘不弹主窗口。程序移动路径后下次启动自动同步任务路径。
- **后台静默自动更新**：启动后在后台检查 GitHub Releases 最新正式版（仅 HTTPS，强制核对 `SHA256SUMS.txt` 后才缓存至 `%LOCALAPPDATA%\ClockCap\updates\`）。就绪后在底栏显示「重启更新 vX.Y.Z」，单击即二次校验哈希、原地替换 `ClockCap.exe` 并重启。

## 状态与操作

首页的处理器和显卡卡片在启动、刷新及操作后读回时显示摄氏温度。显卡显示所选 NVIDIA（NVML）或 AMD Radeon（ADLX）设备的核心温度。处理器优先显示 Intel 封装温度，其次使用 [Core Temp](https://www.alcpu.com/CoreTemp/) 共享的最高核心温度，再使用内嵌 [LibreHardwareMonitorLib](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) 提供的 CPU 温度。没有可用读数时显示「温度暂不可用」（未检测到默认路径 PawnIO 时会补充提示）。

### LibreHardwareMonitor 温度

桌面把 LibreHardwareMonitorLib 0.9.6 打进 `ClockCap.exe`，只采集 CPU 和显卡温度。刷新时会把只读 helper 解压到 `%LOCALAPPDATA%\ClockCap\lhm\0.9.6\` 并启动，不必再运行独立 LibreHardwareMonitor 或本机 Web Server。库采用 MPL-2.0。部分 CPU 温度仍需本机已配置的 PawnIO；NVIDIA 核心温度继续由 ClockCap CLI 直读。

显卡卡片中的「LHM」入口显示 helper 报告的显卡及传感器，含 AMD、Intel 和 NVIDIA。点击可查看完整列表。同型号卡以 LibreHardwareMonitor 设备 ID 区分。该列表用于温度监测，显卡控制使用 ClockCap 当前选中的 NVIDIA UUID 或 AMD ID（`AMD-XXXXXXXX`）。采集失败时该备用源为空，已有直读温度不受影响。

WPF 用 `dashboard --json [--gpu <GPU-UUID|AMD-ID>]` 一次读取探测、CPU 电源方案和选中 GPU 的控制状态与恢复记录。写入完成后会再次调用该命令并确认配置值。单独的 `probe --json`、`cpu status --json`、`gpu offset status` 和 `gpu amd status` 仍可供终端使用。实测负载频率另见 [CPU 实机记录](../README.md#实机记录) 和 [GPU 兼容表](gpu-compatibility.md)。

硬件写入和恢复仍由 Rust CLI 执行。只读命令超时 30 秒，写入命令超时 60 秒；超时后结束 CLI 进程并等待退出。CPU 与 GPU 写入都需要以管理员身份启动桌面程序。桌面使用软件渲染，避免与 NVML 共用 GPU 驱动时窗口消失。`dashboard` 在同一次 CLI 进程内复用一个 NVML 会话，并且不在退出前调用 `nvmlShutdown`。窗口不再每 5 秒自动刷新，请用「刷新状态」或写入完成后的自动读回。异常会写入 `%LOCALAPPDATA%\ClockCap\desktop.log`。CPU 恢复通过 `--if-scheme <GUID>` 核对原先显示的临时电源方案。GPU 恢复及结束恢复通过 `--if-record <ID>` 核对记录身份。两种检查都在恢复锁内进行。记录已变化时，刷新状态后再选择操作。

### 显卡百分比参考与外部调校

首页两个滑条范围都是 80–100%。CPU 优先使用 CPUID `0x16` 提供的有效最大睿频，AMD（`AuthenticAMD`）平台不可用时回退至 SMBIOS Type 4 `Max Speed`，再以 Windows 电源管理报告值作为备用参考。NVIDIA 显卡使用当前可确认的驱动图形时钟曲线平台，按参考频率与保留百分比换算 MHz 降幅；AMD Radeon 显卡通过 ADLX 读取出厂最大图形频率并换算硬上限 MHz。曲线可核对但没有平台时，可给当前选中的 NVIDIA 显卡手动填写参考值。100% 跳过显卡写入。高级视图单独展示实时频率、平台/上限和可读取的驱动最大时钟。

NVIDIA 驱动曲线读取面向所有支持设备放开并做结构与单调性自校验。发现 Afterburner 自定义曲线或驱动逐点偏移明显不一致时，界面显示可读取的曲线来源并禁用显卡调整；曲线状态无法确认时也暂停显卡写入。AMD 显卡检测到非出厂自定义调校（`is_at_factory = false`）时同样阻止覆盖。CLI 在恢复锁内复检状态并在写入前再次核对，写入后读回不符立即尝试回滚。已有恢复记录会保留，处理器可以独立操作。

`dashboard --json` 的 `gpu_curve` 属于选中 UUID，可为空。对象内 `driver_mhz` 和 `afterburner_mhz` 是各自识别到的平台，可独立为空。显卡写入要求 `conflict` 为 `false` 且 `error` 为 `null`，并通过原有权限与驱动检查。单独的 `gpu offset status` 查询偏移及恢复记录。

## 排障

| 现象 | 处理 |
| --- | --- |
| 桌面窗口报告 CLI 缺失或 JSON 版本不匹配 | 重新执行 `.\desktop\build.ps1` 构建最新单文件 `ClockCap.exe`，并清理 `%LOCALAPPDATA%\ClockCap\bin` 后重试。 |
| NVIDIA 自动探测失败或列表为空 | 查看状态栏中的探测错误。已知 GPU UUID 时，可粘贴到「查询 UUID」旁的输入框，直接读取该卡状态和恢复记录。 |
| CPU 或 GPU 写入按钮不可用 | 以同一个 Windows 账户用管理员权限启动桌面程序。GPU 还需核对驱动能力、曲线/调校状态及 [兼容表](gpu-compatibility.md)。 |
| 显卡提示曲线冲突或曲线不可确认 | 在调校工具内确认所需配置，再点「刷新状态」。要保留自定义曲线时，可以继续用 ClockCap 单独管理 CPU。 |
| CPU 恢复提示原方案不存在 | 在 Windows 电源选项中改选其他方案，再点「重新检测」。临时方案不再活动后可「完成恢复」。 |
| 桌面窗口打开后立刻消失 | 重新构建并启动最新的 `ClockCap.exe`。查看 `%LOCALAPPDATA%\ClockCap\desktop.log`。界面使用软件渲染，且不会定时反复初始化 NVML。 |
| GPU 恢复卡显示旧版记录 | 按 [README 的 GPU 恢复说明](../README.md#gpu-图形时钟负偏移)，使用 CLI 按 UUID 处理。 |
| GPU 恢复发现偏移已变化 | 用「重新检测」核对原值、上次应用值和当前读回值。确认需要保留当前设置时，选择「保留当前并结束恢复」。 |

[视觉 token](../desktop/DESIGN.md) · [恢复冲突交互规格](gpu-recovery-ui.md)

## CPU 封装温度

直接读取适用于支持 Package Thermal Management（CPUID Leaf 6 Bit 6）的 Intel 处理器。配置完成后，管理员启动 ClockCap 即可读取，Core Temp 可关闭。未检测到默认路径下的 PawnIO 且 LHM 未返回 CPU 传感器时，桌面端会提示「未检测到 PawnIO」。

1. 安装 [官方签名版 PawnIO 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0)。
2. 从 [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12) 解压 `IntelMSR.bin`，放到 `%LOCALAPPDATA%\ClockCap`。支持的文件 SHA-256 为 `30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12`。
3. 以管理员身份启动桌面，在处理器卡片查看「封装温度」。CLI 的 `probe --json` 输出 `cpu.package_temperature_celsius`，`dashboard --json` 输出 `probe.cpu.package_temperature_celsius`。设备、权限或模块检查失败时，字段为 `null`。

ClockCap 从 PawnIO 的默认 Program Files 安装位置加载 DLL，核对模块字节，并只读取 Intel 温度寄存器。源码构建或切换版本时可复用已配置的驱动和模块。
