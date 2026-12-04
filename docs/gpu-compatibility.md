# GPU 硬上限与时钟偏移兼容表

时钟硬上限指明确指定最高 MHz，并验证负载下的频率和原配置恢复。时钟偏移改变 GPU 的频率曲线，实际 MHz 随负载和驱动调节变化。表中结论以具体硬件、驱动和测试环境为准。

| GPU / 驱动 / 系统 | 核心时钟硬上限 | 图形时钟偏移 | 原设置恢复 | ClockCap 入口 |
| --- | --- | --- | --- | --- |
| GeForce RTX 3090 / 610.88 / Windows x64 | 写入和重置函数已导出；未找到已配置锁频范围的读回接口。未执行硬上限写入试验。 | 管理员权限下验证 −100 MHz。调用指定 P2 后，P0–P15 全部读回 −100 MHz。普通权限写入返回 NVML 权限错误 4。 | CLI 验证统一的 −50 MHz 原值可从 −100 MHz 完整恢复。各 P-state 原值不一致时，CLI 拒绝写入。读回已等于原值时，即使 NVML 缺少写接口，也可以清理记录。 | CLI 和桌面均提供查询、应用及恢复。实机偏移往返通过 CLI 验证，桌面应用后读回通过模拟设备验证。 |

### RTX 3090 实测

2026-12-04，Windows x64，CUDA FP32 矩阵乘法连续负载。各阶段使用同一负载，采样窗口各 4 秒，持续处于 P2，GPU 利用率中位数为 100%。

| 阶段 | 偏移读回 | 核心频率中位数 |
| --- | ---: | ---: |
| 原状态 | 0 MHz | 1710 MHz |
| 应用偏移 | −100 MHz | 1650 MHz |
| 恢复后 | 0 MHz | 1695 MHz |

恢复判定依据是原配置的读回。负载时钟恢复到接近基线，仍随即时负载和温度变化。P2 参数在该驱动上会影响全部可读状态，CLI 按整卡操作保存、验证和恢复偏移。

CLI 非零恢复复测将 P0–P15 预设为 −50 MHz，执行 `apply -100` 后全部读回 −100 MHz，执行 `restore` 后全部读回 −50 MHz。测试结束再将全卡恢复到试验前的 0 MHz，确认恢复记录已清理。

同型号和驱动的曲线冲突只读验证中，Afterburner 自定义曲线平台为 1830 MHz，驱动曲线平台为 1980 MHz，ClockCap 同时报告两个值并停用显卡控制。该场景验证了曲线识别和写入门控。各来源的平台值仅代表各自读出的曲线。

[NVIDIA NVML 查询接口](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html) · [NVIDIA NVML 控制接口](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html)
