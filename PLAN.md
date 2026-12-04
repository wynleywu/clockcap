# 内嵌 LibreHardwareMonitorLib

Summary: 把 LibreHardwareMonitorLib 0.9.6 打进 ClockCap 单文件桌面程序，只开启 CPU 和显卡温度采集。打开即可读取，不必再运行独立 LibreHardwareMonitor 或本机 Web Server。

Context: 当前 `desktop/LibreTemperatures.cs` 只读 `http://127.0.0.1:8085/data.json`。本机没有该进程时备用温度为空。桌面已是单文件 `ClockCap.exe`，刷新在后台线程调用 `Snapshot.Query`。Rust 层继续优先提供 Intel 封装温度、Core Temp 最高核心温度和 NVIDIA 核心温度。WPF 进程曾因 NVML 崩溃，LHM 的 NVAPI 放在独立 helper。

System Impact: 温度备用源从外部 HTTP 改为随程序分发的只读 helper。不改硬件写入、恢复锁或曲线门控。WPF 仍只消费 JSON。

Approach:
- 构建时按 SHA-256 拉取 `LibreHardwareMonitorLib` 0.9.6 与必要托管依赖，编译 `ClockCap.Lhm.exe`，全部嵌入 `ClockCap.exe`。
- 运行时解压到 `%LOCALAPPDATA%\ClockCap\lhm\0.9.6\`，哈希一致则跳过。
- Helper 只 `IsCpuEnabled`/`IsGpuEnabled`，stdout JSON 走现有 `Parse()`。
- 去掉外部 Web Server。超时或失败则该备用源为空。

Changes:
- `desktop/LhmProbe.cs` — helper
- `desktop/LibreTemperatures.cs` — 解压、启动 helper，保留 Parse
- `desktop/build.ps1` — 固定包、编译 helper、嵌入
- `docs/desktop.md` / `PLAN.md` — 同步来源说明
- 不改含他人未提交改动的 `desktop/Program.cs`、`desktop/MainWindow.xaml`

Verification:
- `Parse()` 原有 JSON 夹具
- 本机管理员桌面：NVIDIA 直读仍在；LHM 列出 RTX 3090；无独立 LHM 进程
- cargo 测试与 `.\desktop\build.ps1`

# ClockCap 实机功能测试

在当前 Windows 主机上验证同次构建的 WPF 和 Rust CLI。以 Windows 电源方案、驱动偏移读回和 ClockCap 恢复记录作为判定依据。

## 检查顺序与通过条件

| 优先级 | 场景 | 通过条件 |
| --- | --- | --- |
| P0 | 探针与面板 | 普通权限能启动、刷新并读取 CPU 和 GPU。不存在的 GPU UUID 产生局部错误，CPU 状态仍可读取。 |
| P0 | 现有记录 | 核对临时方案 GUID 和显卡记录 ID。先按记录恢复，确认 CPU 活动方案回到原 GUID、GPU 的 P0–P15 回到原偏移，两条记录均清理。 |
| P0 | CPU 高级入口 | 分别用 2500 MHz 和 60% × 3700 MHz 测试。每次确认活动临时方案及所有频率类别的 AC/DC 读回，关闭重开后可读记录，按临时方案 GUID 恢复。 |
| P0 | GPU 高级入口 | RTX 3090 / 610.88 的曲线检查通过后应用 −100 MHz，核对 P0–P15、UUID 和记录 ID，按 ID 恢复并重新读回。 |
| P1 | 首页组合应用 | 在两条单设备路径都通过后测试。核对百分比换算、应用和关闭限速后的两张卡片及 CLI 读回。GPU 滑块设为 100% 时应跳过 GPU 写入。 |
| P1 | 异常与恢复 | 验证输入校验、普通权限门控、过期身份及 GPU 曲线冲突。先用现有单测或模拟数据覆盖冲突和旧记录。 |
| P1 | 负载效果 | 分别使用同一 CPU 和 GPU 负载测量基线、应用、恢复。每阶段固定预热和采样长度，记录频率中位数、占用率及 GPU 温度和 P-state。配置读回与负载遥测分别判定。 |

## 执行约束

- 每轮只调一个设备，首页组合用例单独执行。开始前确认前一轮基线读回与恢复记录状态。
- 原记录有变化、设备读回失败或配置不符时，停止下一次写入，保留现场和错误输出。测试创建的恢复记录应按其身份恢复，遇到外部变更时保留记录供核对。
- 使用同一 Windows 账户提升权限。记录构建目录、每条命令退出码及关键 JSON 字段。将每个案例标记为通过、失败或未执行。

## 2026-12-04 实测结果

本轮使用当前工作树构建的成对 EXE，环境为 Windows x64、Intel Core i9-10900K、GeForce RTX 3090 和 NVIDIA 610.88。Rust 格式、类型检查、Clippy、30 项单测及 WPF 构建通过。

| 检查 | 结果 |
| --- | --- |
| 只读接口 | 探针、仪表盘、CPU 和 GPU 状态通过。查询不存在的 UUID 时，仪表盘仍返回 CPU 状态，独立 GPU 状态命令退出码为 1。 |
| 普通权限桌面 | 启动后显示两张恢复卡片，数值与 CLI 一致，CPU 和 GPU 应用按钮禁用。 |
| 恢复现有记录 | CPU 从 3326 MHz 恢复原平衡方案。GPU 从 −105 MHz 恢复到 0 MHz。两条记录均清理。 |
| CPU 两档 CLI 往返 | 2500 MHz 和 60% × 3700 MHz 分别读回 2500、2220 MHz。两类 AC/DC 均一致，每次均恢复原平衡方案。 |
| GPU CLI 往返 | P0–P15 从 0 MHz 应用至 −100 MHz，再按记录 ID 恢复到 0 MHz。 |
| 最终独立复核 | 原平衡方案活动，无 ClockCap 临时电源方案或待恢复记录。P0–P15 全为 0 MHz。 |
| 首页组合写入和负载效果 | 本轮未执行。 |

本地执行日志位于 `target/desktop-functional-test/hardware-test.log`。

## 温度显示

- Rust 探针读取 NVIDIA 核心温度和 Core Temp 发布的最高有效 CPU 核心温度，沿用可选硬件读数与 GPU UUID。NVIDIA 回退复用现有整卡枚举查询。
- WPF 在正常卡片和恢复卡片使用同一快照显示摄氏温度。缺失时显示「温度暂不可用」。沿用现有刷新和读回流程。
- 对照实机 NVIDIA 读数，验证 CPU 模拟共享内存及缺失路径，运行仓库验证命令与 WPF 构建。

### Intel CPU 封装温度

- 在 Rust 探针读取 Comet Lake-S（CPUID 06_A5H）封装温度。用已安装的官方 PawnIO，验证官方 IntelMSR 模块的 SHA-256 后将同一份字节传给驱动。应用只调用两个温度寄存器的读接口。
- JSON 单独返回封装温度。WPF 优先显示封装读数，缺失时沿用 Core Temp 最高核心读数及对应标签。
- 验证实机目标温度与数字温差换算、缺少访问权限或模块时的降级、驱动接口失败和 WPF 显示。

### LibreHardwareMonitor 温度

- WPF 状态查询在原有读回上补充本机 LibreHardwareMonitor 的只读温度快照。CPU 读数缺失时按传感器类别备用，显卡温度按来源自身 ID 展示。
- 桌面把 LibreHardwareMonitorLib 打进单文件，经独立 helper 只读 CPU/GPU 温度。构建并打开桌面 dev。无独立 LHM 进程。
