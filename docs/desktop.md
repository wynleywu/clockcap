# Windows 桌面构建与排障

## 构建和运行

在仓库根目录运行以下 PowerShell 命令。

```powershell
.\desktop\build.ps1
.\target\desktop\ClockCap.Desktop.exe
```

需要 Windows x64、系统 .NET Framework x64 C# 编译器，以及 Rust 的 `x86_64-pc-windows-msvc` 工具链。构建目录默认是 `target/desktop`，可以用 `-OutputDirectory` 指定其他目录。桌面程序和配套的 `clockcap.exe` 应来自同一次构建并放在同一目录。

## 状态与操作

WPF 用 `probe --json` 发现设备及读取时钟，用 `cpu status --json` 和 `gpu offset status <GPU-UUID> --json` 读取配置与恢复记录。写入完成后会重新读取并确认配置值。实测负载频率另见 [CPU 实机记录](../README.md#实机记录) 和 [GPU 兼容表](gpu-compatibility.md)。

硬件写入和恢复仍由 Rust CLI 执行。CPU 恢复通过 `--if-scheme <GUID>` 核对原先显示的临时电源方案。GPU 恢复及结束恢复通过 `--if-record <ID>` 核对记录身份。两种检查都在恢复锁内进行。记录已变化时，刷新状态后再选择操作。

## 排障

| 现象 | 处理 |
| --- | --- |
| 桌面窗口报告 CLI 缺失或 JSON 版本不匹配 | 重新构建，确认两个可执行文件来自同一次构建并在同一目录。 |
| NVIDIA 自动探测失败或列表为空 | 查看状态栏中的探测错误。已知 GPU UUID 时，可粘贴到「查询 UUID」旁的输入框，直接读取该卡状态和恢复记录。 |
| RTX 3090 写入按钮不可用 | 核对 [兼容表](gpu-compatibility.md) 中的型号与驱动。执行写入时，以同一个 Windows 账户用管理员权限启动桌面程序。 |
| GPU 恢复卡显示旧版记录 | 按 [README 的 GPU 恢复说明](../README.md#gpu-图形时钟负偏移)，使用 CLI 按 UUID 处理。 |
| GPU 恢复发现偏移已变化 | 用「重新检测」核对原值、上次应用值和当前读回值。确认需要保留当前设置时，选择「保留当前并结束恢复」。 |

[视觉 token](../desktop/DESIGN.md) · [恢复冲突交互规格](gpu-recovery-ui.md)
