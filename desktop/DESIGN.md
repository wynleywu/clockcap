# ClockCap 桌面设计

视觉 Token 参考 GitHub 上 Apple HIG 社区规范（[dickwu/apple-design-skill](https://github.com/dickwu/apple-design-skill) 中的 `references/hig/color.md` 与 `materials.md`），采用 **Apple HIG Dark Mode 实色三层表面**，去除半透明玻璃、装饰渐变与重阴影，确保 WPF `SoftwareOnly` 软件渲染下清晰利落。设计 Token 的运行时来源是 [Theme.xaml](Theme.xaml)。

## 色彩 Token

| Token | 色值 | 用途 |
| --- | --- | --- |
| `Canvas` | `#141416` | 窗口主画布（中性深灰黑） |
| `Surface` | `#1C1C1E` | 设备卡片表面（`secondarySystemBackground`） |
| `ControlFill` / `Hover` | `#2C2C2E` / `#3A3A3C` | 输入框、下拉框、次级胶囊按钮（`tertiarySystemBackground`） |
| `Separator` | `#2E2E30` | 底栏与恢复卡片内 1px 分隔线 |
| `Ink` / `Secondary` / `Muted` | `#F5F5F7` / `#98989D` / `#636366` | 标题/数值、副标题/型号、弱提示与单位 |
| `Accent` / `AccentHover` | `#0A84FF` / `#409CFF` | 主 CTA 按钮、滑块激活轨、键盘焦点环、顶部 2px 加载条 |
| `Active` | `#30D158` | Toggle Switch 开启态、限速运行中状态 |
| `Alert` / `AlertSurface` | `#FF9F0A` / `#241D14` | 恢复冲突标题与原位恢复卡片背景 |

## 布局与降噪规范

- **固定单页尺寸**：默认窗体 `780 × 476`（`MinWidth 700`、`MinHeight 476`），启动时通过 Win32 `DwmSetWindowAttribute(20)` 开启原生暗色标题栏。顶部状态行（`66px`）+ 双栏等高设备卡（`266px`）+ 固定底栏（`46px`），切换「简易视图 / 高级设置」、拨动设备开关或进入恢复态时，窗口外框与底栏位置均不跳动。
- **占位隐藏代替折叠**：简易视图中关闭 CPU 或 GPU 开关时，下方 `74px` 滑块与参考频率槽位使用 `Visibility.Hidden` 占位，避免卡片高度抖动。
- **高级视图防撑开**：CPU 切换「百分比」时，参考频率输入框与目标值同行并排；GPU 探测为空或失败时，手动 UUID 查询行原地替换下拉选卡。
- **原位卡片恢复**：CPU / GPU 出现待恢复记录时，对应设备卡片在原位切换为恢复态（详见 [恢复冲突交互规格](../docs/gpu-recovery-ui.md)），即使双设备同时待恢复也可一页完整展示。
- **排版与无障碍**：中文界面沿用 `Segoe UI Variable, Segoe UI, Microsoft YaHei UI`，数值与偏移使用 `Cascadia Mono / Consolas` 等宽字体；所有交互控件（Toggle Switch、滑块、胶囊按钮、暗色下拉框）均提供 `2px` 键盘焦点环与 `AutomationProperties`。
