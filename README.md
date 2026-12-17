# GaleDeck · 游匣性能中枢

面向 **戴尔游匣 G 系列** 笔记本的开源原生性能控制软件。把 Alienware Command Center（AWCC）的固件热策略、双风扇直驱与 Windows 处理器电源策略放进同一个低开销界面，并补上六点温控曲线、自动场景、基线回滚、遥测导出与命令行能力。**v0.2.2** 在自绘标题栏补齐可见的最小化、最大化 / 还原、关闭按钮并实际验证交互；**v0.2.1** 将固件桥接脚本内嵌进 EXE，成为可单独下载运行的单文件版本；**v0.2.0** 重点重做了 G 极速、高清界面与启动体验。

> 原生 Rust + Win32 + GDI+，主程序约 **0.76 MB**。无 Electron、WebView2、.NET 桌面运行时、内核驱动或 GaleDeck 后台服务。

![GaleDeck 性能总览](docs/screenshots/home.png)

*上图是模拟后端的界面截图，用固定数据展示版式；真实硬件实拍与实测见下文。*

## v0.2.0：这一版解决了什么

| 问题 | v0.2.0 的做法 |
| --- | --- |
| 旧版点 G 模式只写固件 `0xAB`，轻载或持续运行后转速回落，并没有真正双扇满转 | 新增 **G 狂暴 / Extreme**：写 Custom `0x00`，CPU、GPU 两路风扇都按 **100% 目标**周期写入，约 320 ms 一次，不受普通曲线 1.2 秒节流或“目标相同不重写”限制。目标值、模式与实测 RPM 分开显示。 |
| 打开主程序有常驻黑色命令行窗口 | 发行 GUI 改为 Windows 图形子系统，不分配控制台。检测到非管理员时通过 `ShellExecuteW("runas")` 请求 UAC；只保留 Windows 自己的提权提示。固件桥接 PowerShell 在 `CREATE_NO_WINDOW` 下运行，无可见窗口。 |
| 高分屏文字发虚、截图只有低分辨率 | 进程采用 Per-Monitor DPI Awareness V2，处理 `WM_DPICHANGED`，在原生物理像素位图上用 GDI+ 抗锯齿绘制，不再把低分辨率画面放大。实机 125% 缩放下抓取到 **1800 × 960** 的清晰窗口。 |

## 功能地图

### 01 性能总览

- 当前热策略、CPU / GPU 温度、风扇实测转速、处理器负载、独显功耗一屏总览。
- 趋势图支持 **温度 / 风扇转速 / 负载**，曲线按实际采样数铺满时间轴，纵轴刻度正确映射。
- 场景卡片只在 GaleDeck 确实接管时高亮；固件自发处于 Custom `0x00` 时显示中性的「固件自管」，不会误报 G 模式或均衡。
- 自动托管状态、供电状态与控制链路延迟实时刷新。

### 02 散热工坊

- **固件托管**：交还 AWCC / EC 固件策略。
- **智能曲线**：六个可拖动节点（默认 32 / 36 / 44 / 58 / 78 / 100%），按热区线性插值；内置安静、均衡、强劲预设，常规写入节流 1.2 秒。
- **手动定速**：CPU、GPU 两路分别设置，范围 30–100%。
- **G 狂暴满转**：Custom 热表 + 双路 100% 直驱保活。若外部程序把热策略改走，下一次保活会尝试恢复 Custom；仅应在接通电源、散热正常且可接受高噪声时使用。
- **失效安全**：任一有效热区达到 92°C，曲线/手动模式立刻把全部风扇目标设为 100%；连续两次缺失温度或写入失败，交还固件托管并记录原因。G 狂暴本身不依赖温度阈值降速。任何软件保护都只在进程正常运行且固件响应时有效。

![散热工坊](docs/screenshots/cooling.png)

### 03 场景中心

| 场景 | GaleDeck 实际写入的热策略 | AC 接通电源 | DC 使用电池 |
| --- | --- | --- | --- |
| **G 极速** | **Custom `0x00` + 双风扇 100% 周期保活** | 睿频档 5、EPP 0、频率上限 100% | 睿频档 2、EPP 25、上限 100% |
| **均衡** | Balanced `0xA0`（或固件回报的均衡 ID） | 睿频档 2、EPP 25、上限 100% | 睿频档 2、EPP 50、上限 100% |
| **静音** | Quiet `0xA3`（不支持时回退均衡） | 睿频档 0、EPP 55、上限 82% | 睿频档 0、EPP 75、上限 72% |
| **续航** | Power Saver `0xA5`（不支持时回退均衡） | 睿频档 0、EPP 100、上限 80% | 睿频档 0、EPP 100、上限 65% |

- 固件 `0xAB` 仍是探测到的 G 系列能力元数据，但 **不再是 GaleDeck G 极速的写入目标**。
- 自动托管总开关默认关闭；可分别开启游戏自动 G、离电自动续航、电源联动。规则仅在 GaleDeck 运行时生效。
- 场景页的「恢复接管前状态」与 CLI `rollback` 均按首次接管前落盘的基线恢复。

![场景中心](docs/screenshots/scenarios.png)

### 04 电源调校与 05 诊断

- 原生读写当前 Windows 电源方案 `PROCESSOR_SETTINGS` 的睿频模式、能效偏好 EPP、最大频率上限；AC / DC 独立编辑，先改草稿再应用。
- 诊断页展示型号、BIOS、管理员权限、热策略/电源 API、关联传感器、实时温度、运行日志与告警；`doctor` 在命令行给同样的逐项结论。
- `--simulate` 使用独立模拟后端与明显标识，不写真实硬件，可用于截图、开发和测试。

![电源调校](docs/screenshots/tuning.png)

## 快速开始

1. 下载独立版 `GaleDeck.exe`（v0.2.2），放在任意普通可写目录即可；无需解压，也无需附带其他文件。
2. **直接双击 `GaleDeck.exe`**。程序会请求管理员权限（固件 ACPI 写入需要），确认后只出现 GaleDeck 原生界面；没有 `.cmd`、没有常驻黑色控制台。窗口右上角提供清晰可见的最小化、最大化 / 还原与关闭按钮，标题栏空白区域可拖动，窗口边缘可调整大小。若需要先看界面，可在“运行”窗口执行 `GaleDeck.exe --simulate`。
3. v0.2.1 的桥接脚本在编译时内嵌到 EXE，由系统自带 Windows PowerShell 5.1 的 `System.Management` 以内存命令加载，不写临时脚本。无需把 `awcc_bridge.ps1` 放在旁边，也无需 PowerShell 7 或额外模块。
4. 首次建议先在「诊断与日志」查看自检结果，再用均衡 / 静音验证，之后试 G 极速或曲线。不要同时运行 AWCC 的风扇/性能调优模块。
5. 结束后在「场景中心」点恢复。需要终端自动化或 CSV 命令导出时，可下载带 `galedeck-cli.exe` 的完整 ZIP 发行包。

完整 ZIP 发行包还提供 `galedeck-cli.exe`：与 GUI 同一 Rust 核心的独立控制台客户端，供终端、脚本和自检使用。单独发布的 `GaleDeck.exe` 是纯图形程序，不向终端打印 CLI 输出；它不依赖同目录的桥脚本或 CLI 文件。

## 真实硬件验收

测试机：**Dell G15 5520，BIOS 1.44.0，i7-12700H + RTX 3060 Laptop，Windows 11 26100**。固件报告风扇 ID 50/51、温度传感器 257/262、额定最高 4800 RPM。

### G 极速：最终原生窗口 GUI 的真实采样

![真机 G 狂暴满转的散热工坊](docs/screenshots/live-gmode.png)

这张图取自 **真实后端、真实固件写入后的运行中窗口**，并非模拟数据：目标占空比两路均为 **100%**，实时读数 CPU 风扇 **4,830 RPM**、GPU / 系统风扇 **4,761 RPM**，CPU 约 87°C、G 模式标记为当前场景。多次真机运行中观察到两路约 **4,700–4,807 RPM**（例：4761/4807、4830/4761），接近该机 4800 RPM 的额定上限。不同批次、温度、固件调度与瞬时负载可能造成读数波动；这里的结论是实测两路持续高速，不承诺每个采样都恰好等于额定值。

为什么不用 `0xAB`：在这台机上仅激活 `0xAB` 时，轻载仍可能只有约 1,500 RPM；频繁写 100% boost 又观察到 CPU 侧被固件降低、两扇不对称。最终采用的路径是 **Custom `0x00` + 双路 100% 周期直驱**；这是实机反复对照后得到的结果，也是 v0.2.0 的核心修复。

保活停止后的截图（新启动的只读查看进程）显示「固件托管」、目标占空比 `--`，两扇因惯性短时仍在约 4,690 RPM，随后由固件衰减回落。这说明进程退出后直驱保活确实停止，且界面不会伪称仍在接管；需要恢复接管前策略时仍请使用恢复按钮或 `rollback`。

### 高清与无黑窗

- 实机 DPI 125%，最终窗口截面截图 1800 × 960，中文、数字与细线清晰。
- 最终默认构建为 windows 子系统，启动只显示原生窗口；没有 cmd 窗口。自动化在提升权限的桌面会话中成功完成真实 WMI 读取与 G 极速端到端写入。
- 自动化环境给编译产物继承的完整性标签偏低时，WMI 提供程序会拒绝 InvokeMethod；发行前已把产物设为 Medium，普通管理员提权可正常运行。若其他机器仍报 `Access denied`，以管理员运行 `galedeck-cli.exe doctor`，确认没有其他控制中心占用并检查安全软件是否阻止子进程。

## 命令行客户端

下例用发行包的 `galedeck-cli.exe`；默认 `--simulate` 不会接触硬件。

```text
galedeck-cli status [--json] [--simulate] [--data-dir DIR]
galedeck-cli doctor [--simulate]
galedeck-cli scenario <gmode|balanced|quiet|saver>
galedeck-cli fan firmware
galedeck-cli fan curve [--preset quiet|balanced|performance] [--duties a,b,c,d,e,f]
galedeck-cli fan manual <cpu%> <gpu%>
galedeck-cli power [show]
galedeck-cli power preset <quiet|balanced|gmode|saver>
galedeck-cli power set [--boost-ac N] [--boost-dc N] [--epp-ac N] [--epp-dc N]
                       [--max-ac N] [--max-dc N]
galedeck-cli auto show | main <on|off> | game <on|off> | battery <on|off> | link <on|off>
galedeck-cli telemetry <on|off>
galedeck-cli rollback
galedeck-cli export [--output FILE.csv]
galedeck-cli version | help
```

```powershell
# 自检与实时状态
.\galedeck-cli.exe doctor
.\galedeck-cli.exe status --json

# 模拟全链路，不触碰硬件
.\galedeck-cli.exe status --simulate
.\galedeck-cli.exe scenario gmode --simulate
.\galedeck-cli.exe export --simulate

# 真机场景与手动转速
.\galedeck-cli.exe scenario gmode
.\galedeck-cli.exe fan manual 62 58
.\galedeck-cli.exe power set --epp-ac 15 --boost-ac 4
.\galedeck-cli.exe rollback
```

CLI 是短生命周期控制/诊断客户端：`scenario gmode` 会执行首次写入与电源联动，但进程结束后没有周期保活，G 极速的持续满转需要保持 GUI 运行。`fan manual` / `fan curve` 同样适合一次性设置或脚本诊断。想要实时自动托管、曲线跟随或 G 狂暴持续保活，请使用原生窗口主程序。JSON、批处理 Barrier、CSV 十列导出的实现见源码与测试。

## 数据与恢复

默认目录 `%LOCALAPPDATA%\GaleDeck`，可用 `--data-dir DIR` 重定向。

| 路径 | 内容 |
| --- | --- |
| `config.ini` | 自动托管、风扇模式（含 `extreme`）、曲线、手动占空比、电源草稿、轮询周期、游戏进程 |
| `rollback.ini` | 首次改写前捕获的固件 profile、各风扇 boost、AC/DC 处理器设置 |
| `telemetry\telemetry-YYYY-MM-DD.csv` | 按日追加的遥测 |
| `exports\galedeck-cli-*.csv` | 即时导出的历史快照 |

恢复的是 GaleDeck 接管前保存的基线，不是凭空重置成出厂默认。退出后硬件可能保持最后的档位；恢复请用 GUI 的恢复按钮或 CLI `galedeck-cli.exe rollback`。退出 G 后转速因惯性短暂保持高位是正常的，保活与目标值已停止。

## 构建与测试

环境：Windows 10/11 x64、Rust 1.82+、MSVC C++ Build Tools。本仓库验证环境为 Rust 1.100.1；依赖仅 `windows 0.62.2`，可完全离线使用 Cargo 缓存构建。

```powershell
# 1) 默认构建：原生窗口 GUI（无控制台）
cargo test --release
cargo build --release
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck.exe -Force

# 2) CLI：同一入口关闭 windows-gui feature
cargo build --release --no-default-features
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck-cli.exe -Force

# 3) 再构建默认 GUI，使 target\release\galedeck.exe 是发行主程序
cargo build --release
Copy-Item target\release\galedeck.exe dist\GaleDeck\GaleDeck.exe -Force
```

两种构建共用目标文件名，所以每次构建后立即复制成对应发行名。`src/backend/awcc_bridge.ps1` 通过 `include_str!` 编译进 EXE，运行时以 PowerShell `-EncodedCommand` 传给隐藏子进程，不依赖外部脚本；`GALEDECK_AWCC_SCRIPT` 仅保留为测试协议伪实现的显式覆盖入口。单文件 GUI 发行不必携带脚本，完整 ZIP 继续包含 GUI、CLI、脚本源副本、许可证、README、截图与技术文档。

已执行验证：Release **10 项单元/集成测试全部通过**。覆盖场景切换/基线回滚、手动风扇、六点曲线插值与边界、92°C 失效安全、配置往返、电源范围钳制、批量命令有序与 CSV 导出、`g_extreme_reapplies_full_fans_and_recovers_drift`（Extreme 持续重写双100%、外部改走热策略后夺回 Custom、切均衡停止直驱），以及新增的内嵌 PowerShell 命令编码测试。v0.2.1 单文件 EXE 已复制到不含脚本的隔离目录，在真实 G15 5520 上独立读取遥测并进入 G 狂暴：两路目标 100%，实测约 4,819 / 4,784 RPM。

## 架构

```text
galedeck.exe（windows 子系统 / Win32 / GDI+ / Per-Monitor V2 DPI）
   │  UI 只绘制、命中测试、发 Command；不直接写硬件
   ▼
Agent 工作线程 · 单线程状态机
   场景 / 自动托管 / 六点曲线 / G狂暴320ms保活 / 防过热 / 回滚 / 7200点历史 / CSV
   │ trait Backend
   ├─ MockBackend（确定性模拟，不触碰硬件）
   └─ RealBackend（Windows）
        ├─ Rust 原生：Power API、CPU 使用率、电池、前台进程、nvidia-smi、遥测
        └─ awcc_bridge.ps1（隐藏的系统 PowerShell + System.Management）
             └─ root\wmi:AWCCWmiMethodFunction → Thermal_Information / Thermal_Control / GetFanSensors
```

- 实测 `windows-rs` 普通 COM 代理的 `ExecMethod` 在该 ACPI 提供程序返回 `0x80041003`，而 .NET `System.Management` 的受保护 WMI 路径可读写；因此只用很薄的托管桥处理三个白名单方法，其余全部原生。桥接无网络、无运行时临时落盘、按行 uint32 参数、退出回收。
- `Patch 0x00` 的 `Thermal_Control` 编码、boost 保活、能力探测、回滚和状态机细节见 [docs/PROTOCOL.md](docs/PROTOCOL.md)。

## 兼容性与已知边界

- **已验证机型**：Dell G15 5520 / BIOS 1.44.0。其他游匣 G 型号通常共享接口，但 EC 档位、传感器映射、boost 响应可能不同，请先 `doctor` 并以实测 RPM 判断效果。非戴尔或固件不提供接口时，原生 GUI 会提示后端不可用；可用 `--simulate` 体验。
- G 极速使双扇持续高速，噪声和积尘明显增加；仅在接通电源和散热正常时使用。GaleDeck 不改写 GPU 超频、电压墙或 EC 固件。
- 手动/曲线目标 30–100% 为经过固件实证的安全范围；厂商固件可能对具体 RPM 做闭环调节。目标百分比不是精确 RPM 标定。
- Windows 电源调校作用于当前活动电源方案，不创建新方案；与厂商工具同时改同一项可能互相覆盖。
- CPU/GPU 指标来自系统计数器与 `nvidia-smi`，瞬时口径可能与任务管理器略异；无 NVIDIA 工具时相关字段为空，不影响热策略。
- 本次实机报告来自一台 G15 5520 和特定 BIOS；更大范围型号矩阵、数字签名安装器、云同步不在 v0.2.0 范围。

## 参与贡献与许可

欢迎提交其他游匣型号的 `doctor` 输出（隐藏个人信息）、固件能力差异、界面和测试改进。提交前运行 `cargo fmt`、Release 测试与构建。本项目以 [GPL-3.0-or-later](LICENSE) 发布；GaleDeck 是独立社区项目，与 Dell / Alienware 无隶属或背书关系，不包含厂商二进制或反编译代码。

**GaleDeck** — 把性能调校交还给机器的主人。
