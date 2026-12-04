# ClockCap 桌面设计

视觉 token 参考 GitHub 上 VoltAgent 的 [Apple DESIGN.md](https://github.com/VoltAgent/awesome-design-md/blob/main/design-md/apple/DESIGN.md)。这是对 Apple 网页的社区分析。ClockCap 的布局、硬件状态与恢复交互采用本项目设计，使用 Windows 系统字体和窗体。

| 用途 | Token |
| --- | --- |
| 窗口背景 | #F5F5F7 |
| 卡片表面 | #FFFFFF |
| 主文字 | #1D1D1F |
| 分隔与描边 | #E0E0E0 |
| 操作与键盘焦点 | #0066CC、#0071E3 |
| 卡片圆角与内距 | 18 与 24 DIP |

主要层级来自标题和大号 MHz 读数。灰白表面区分卡片和读回区域，蓝色表示可执行操作。设备状态用文字表达。GPU 恢复记录出现时，展开独立恢复卡，展示原值、请求值和当前读回值。设计 token 的运行时来源是 [Theme.xaml](Theme.xaml)。
