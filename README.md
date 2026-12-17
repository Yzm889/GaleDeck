# GaleDeck · 游匣性能中枢

面向 **戴尔游匣 G 系列** 笔记本的开源原生性能控制软件。GaleDeck 把 Alienware Command Center（AWCC）的固件热策略、双风扇直驱与 Windows 处理器电源策略放进同一个低开销的中文界面，并补上六点温控曲线、自动场景、托盘常驻、控制结果校验、预设导入导出、基线回滚与遥测。

> **v0.3.0 · 可靠性与日常易用**：关闭窗口可驻留托盘继续保活；自动托管增加防抖与手动优先；G 极速读写目标之外还核验转速反馈；游戏名单、预设和窗口行为都可在「自动与预设」中管理。

![GaleDeck 性能总览](docs/screenshots/home.png)

*上图由 v0.3.0 模拟后端生成，用固定场景展示版式，界面明确标注“模拟遥测 / 模拟后端”。真实硬件截图与实测见下文。*

原生 Rust + Win32 + GDI+，窗口程序约 **0.8 MB**。无 Electron、WebView2、.NET 桌面框架、内核驱动或 GaleDeck 系统服务。源码以 GPL-3.0-or-later 发布，构建仅依赖 `windows 0.62.2`。

## v0.3.0：这一版解决了什么

| 之前的痛点 | v0.3.0 的做法 |
| --- | --- |
| 点关闭就退出，无法继续给手动风扇、曲线或 G 极速保活 | 「关闭窗口时驻留托盘」默认开启。标题栏关闭只隐藏窗口，后台线程照常采样、托管与保活。左键托盘图标恢复窗口；右键可恢复接管前状态或**交还固件并退出**。 |
| 游戏进程或电源切换瞬间就写 EC，手动选择又可能很快被自动规则抢回 | 自动切换要求上下文键连续稳定 **3 秒**（可选 1 / 2 / 3 / 5 / 10 秒），到时才执行一次。手动场景在当前上下文内优先，只有供电、游戏命中或托管开关变化后才重新评估。 |
| 写入了 100% 目标，却无法确认固件是否真的把两路风扇拉起来 | G 极速约 320 ms 周期写双路 100% 之外，还读取每路 RPM 反馈。以固件报告的额定上限与接管前基线计算预期；8 秒后仍远低、单边不响应或转速回落会显示告警与实测峰值，不再用一个固定的“3500 RPM”草率判定。 |
| 游戏名单、运行行为、调校方案只能手改 INI 或重配 | 新页「自动与预设」：开关托管、添加 / 移除 `.exe` 前台进程名、切换防抖；导出 / 导入可移植的 `.galedeck.ini`。 |

v0.2.x 的基础保留并继续验证：Windows 图形子系统无黑窗、启动必要时请求 UAC、Per-Monitor DPI Awareness V2（实机 125% 输出原生 1800 × 960）、自绘标题栏的最小化 / 最大化还原 / 关闭按钮、内嵌 AWCC 桥接脚本的单文件 EXE。

## 功能地图

### 01 性能总览

- 当前实际场景、CPU / GPU 温度、实时风扇转速、处理器负载、独显功耗与供电状态一屏总览。
- 趋势图支持 **温度 / 风扇转速 / 负载**；横轴按实际采样铺满，纵轴刻度正确映射。
- 场景卡只在 GaleDeck 确实接管时高亮；固件自发处于 Custom `0x00` 时显示中性的「固件自管」。G 卡仅在 `active_scenario=GMode` 时高亮，不会把 legacy `0xAB` 或裸 Custom 误报成 G。
- G 极速的底部状态和散热页同步显示转速反馈处于 **核验中 / 提速已核验 / 低于预期**。

### 02 散热工坊

- **固件托管**：交还 AWCC / EC 固件策略。
- **智能曲线**：六个可拖动节点（均衡预设 32 / 36 / 44 / 58 / 78 / 100%），按热区线性插值；内置安静、均衡、强劲方案，常规写入节流 1.2 秒。
- **手动定速**：CPU、GPU 两路分别设置，范围 30–100%，可离开窗口继续运行。
- **G 狂暴满转**：Custom `0x00` + 双路 100% 周期直驱。若外部控制中心把 profile 改走，下一轮尝试取回；仅在接通电源、散热正常且能接受高噪声时使用。
- **失效安全**：曲线 / 手动模式下任一有效热区达到 92°C，立即把双扇目标设为 100%；连续两次缺失温度或写入失败则交还固件并记录原因。G 极速本身不做温度降速，软件保护仅在进程正常运行且固件响应时有效。

![散热工坊](docs/screenshots/cooling.png)

### 03 场景中心

| 场景 | GaleDeck 实际写入的热策略 | AC 接通电源 | DC 使用电池 |
| --- | --- | --- | --- |
| **G 极速** | **Custom `0x00` + 双风扇 100% 周期保活** | 睿频档 5、EPP 0、频率上限 100% | 睿频档 2、EPP 25、上限 100% |
| **均衡** | Balanced `0xA0`（或固件回报的均衡 ID） | 睿频档 2、EPP 25、上限 100% | 睿频档 2、EPP 50、上限 100% |
| **静音** | Quiet `0xA3`（不支持时回退均衡） | 睿频档 0、EPP 55、上限 82% | 睿频档 0、EPP 75、上限 72% |
| **续航** | Power Saver `0xA5`（不支持时回退均衡） | 睿频档 0、EPP 100、上限 80% | 睿频档 0、EPP 100、上限 65% |

- 固件 `0xAB` 仍作为探测到的 G 系列能力元数据保留，但 **不是 GaleDeck G 极速的写入目标**。
- 自动托管总开关默认关闭，可分别开关游戏自动、离电自动续航与电源联动；现在还可设防抖和游戏名单。规则运行于 GaleDeck 的 Agent 线程，没有安装服务。
- 场景页的「恢复接管前状态」与 CLI `rollback` 都按首次接管前落盘的基线恢复。恢复是显式动作，在恢复前后台保活仍可能持续写入。

![场景中心](docs/screenshots/scenarios.png)

### 04 电源调校

- 原生读写当前 Windows 活动电源方案的 `PROCESSOR_SETTINGS`：睿频模式、能效偏好 EPP、最大频率上限；AC / DC 独立草稿后应用。
- 可载入场景电源预设，也可手动设置；GaleDeck 不创建新电源方案，不写 GPU 电压、核心超频或 EC 固件。

![电源调校](docs/screenshots/tuning.png)

### 05 诊断与日志

- 展示型号、BIOS、管理员权限、热策略 / 电源 API、风扇与关联传感器、实时温度、运行日志与告警；CLI `doctor` 给同样的逐项结论。
- 警报优先级覆盖致命错误、日志错误、电源读取失败、运行时提醒与设备备注。

![诊断与日志](docs/screenshots/diagnostics.png)

### 06 自动与预设

- 四个托管开关：总开关、游戏自动 G、离电自动续航、联动 Windows 电源策略。每次变化都有记录，手动操作在当前上下文优先。
- **防抖**：1 / 2 / 3 / 5 / 10 秒（底层接受 500–30000 ms）。自动规则按上下文键判断，只有键变化才计时；计时中对齐的动作会被取消。到期只消费一次，失败只记一次，不会每轮向 EC 重写。
- **游戏名单**：默认包含 Cyberpunk2077.exe、GTA5.exe、eldenring.exe、cs2.exe、valorant.exe、League of Legends.exe、ForzaHorizon5.exe、BlackMythWukong.exe、DeltaForceClient-Win64-Shipping.exe。可按前台 `.exe` 名添加或移除，忽略大小写去重，仅取 basename，限制 120 字符与危险分隔符。
- **窗口与常驻**：默认关闭按钮隐藏到托盘，继续采样、CSV 日志、自动规则与风扇保活。`关闭窗口时驻留托盘` 关闭后，标题栏关闭会通过优雅退出流程交还固件并结束。托盘右键「交还固件并退出」在任意配置下都走这条流程。
- **可移植预设**：导出 `.galedeck.ini`，含风扇模式、六节点曲线与名称、手动两路目标、电源 AC/DC 草稿、自动托管开关、防抖、窗口与 CSV 偏好、游戏名单。使用带版本头的明文 INI，可读可审。不导出机器身份、遥测历史、回滚快照。导入先完整解析、验证关键字段、限幅，再由用户在系统文件选择器中明确选中；成功才应用到引擎并保存。

![自动与预设](docs/screenshots/rules.png)

## 快速开始

1. 从 [Releases](https://github.com/Yzm889/GaleDeck/releases/latest) 下载 v0.3.0 独立版 `GaleDeck.exe`（约 0.8 MB），放到任意普通可写目录即可。无需其他文件、无需安装。
2. **直接双击 `GaleDeck.exe`**。需要固件写入时程序请求管理员权限（原生 UAC 提示），之后只显示 GaleDeck 界面，无 `.cmd`、无可见控制台。只体验界面可在“运行”执行 `GaleDeck.exe --simulate`；模拟不请求提权，也不写硬件。
3. 发行 GUI 是 Windows 图形子系统；AWCC 桥接脚本通过 `include_str!` 编译进 EXE，由系统自带 Windows PowerShell 5.1 的 `System.Management` 以 `-EncodedCommand` 在内存运行，配 `CREATE_NO_WINDOW`。不写临时脚本，无需 PowerShell 7、Python 或 .NET SDK。
4. 首次先看「诊断与日志」，再用均衡 / 静音验证，之后试 G 极速或曲线。不要同时运行 AWCC / TCC 的风扇或性能调优模块。
5. 想结束保活：右键托盘图标 →「交还固件并退出」，等待数秒让引擎恢复接管前基线并退出；或先在「场景中心」点恢复。X 默认只是隐藏窗口，不是退出！在「自动与预设」关闭驻留开关后，X 会交还并退出。

完整 ZIP 还提供同核心编译的 `galedeck-cli.exe`，用于终端、自检和脚本。单独发布的 `GaleDeck.exe` 是纯图形程序，不向终端打印 CLI 输出。托盘由 IShell_NotifyIcon 原生 API 实现，无额外运行时。

## 真实硬件验收

测试机：**Dell G15 5520，BIOS 1.44.0，i7-12700H + RTX 3060 Laptop，Windows 11 26100**。固件报告风扇 ID 50/51、关联温度传感器 257/262、每路额定上限 4800 RPM。开发环境的工具子进程可能是 Low 完整性；真机回归时使用 Medium 标签的发行候选，由提升的桌面会话启动。

### G：100% 直驱、反馈核验与退出恢复

![真机 G 模式的反馈核验](docs/screenshots/live-gmode.png)

- 这是 v0.3.0 **真实后端**的截面，不是模拟：G 极速激活，Custom `0x00`，两路目标占空比 100%，实时 CPU 风扇 **4,228 RPM**、GPU / 系统风扇 **3,973 RPM**，上方显示「G 100%直驱 · 双扇提速已核验」。当时是接近空载的全新会话，风扇还在加速；测试在 17 秒自动结束。早先较长运行与高负载对照在相同直驱策略下记录过 4,500–4,830 RPM；它不是每个采样、每台机器都能恰好等同额定的保证。
- 为什么不用 `0xAB`：本机只激活 `0xAB` 时轻载约 1500–2200 RPM，boost 自行衰减；`0xAB` 下频繁写 100% 也观察到一路升高、CPU 侧降到约 1500 RPM。最终采用 **Custom `0x00` + 双路 100% 周期直驱**。
- 如何判定反馈：`FanInfo.max_rpm` 取自只读的 `Thermal_Information 0x09`，本机为 4800。基线不是接近上限时，预期为 `max(80% 上限, 基线 + 300 RPM)`；若基线已在额定 90% 以上，只要求不明显回落。每路用接入 G 后的峰值比较；约 8 秒后仍有一路不足即展示「G 转速反馈低于预期」及实际峰值。阈值随设备能力计算，数值未触及预期不冒充已验证。界面区分 **目标 100% / 固件报告的 boost / 实测 RPM / 核验结论**。
- 真机回归：此前宽松阈值下 16 秒截图曾为 3893 / 4005 RPM，因此 v0.3.0 收紧了说明与阈值，不把仅高于固定值称为“满转”。收紧后的 17 秒测试通过并输出上面的真实截图，峰值约 4228 / 3973，当前读数仍在上升；温度约 40 多度。高负载或不同固件可能得到不同的转速曲线，应看 RPM 核验、温度与噪声，而不是只看百分比。
- 停止保活后实测：正常退出后没有 `galedeck` 残留，桥读到固件回到 `0x00` 自管、boost 衰减、转速因惯性回落，`rollback.ini` 被清除；若标题栏只隐藏到托盘，CSV 继续增长，duty 100/100、RPM 仍持续被保活。

### 托盘、无黑窗与高 DPI

- 真机窗口黑盒验证：发 `WM_CLOSE` 后窗口不可见但进程与隐藏桥仍存活，CSV 在隐藏期间继续增长并保持 duty 100/100；`WM_COMMAND 1001` 恢复显示；`WM_COMMAND 1003`（与托盘退出共用路径）后进程数秒内干净退出，没有孤儿桥。健康检查仍在兜底，正常退出有 3 秒超时后强制结束的边界。
- 窗口程序默认构建为 windows 子系统；自动化从提升桌面启动真实 GUI，接收物理 WMI 遥测并截图成功，只有主窗口。桥的 PowerShell 子进程不可见且随主进程回收。
- DPI 125% 下采用 Per-Monitor V2、`Canvas::new_scaled` 在原生像素 PARGB 位图重绘；六个页面最终文档图均为 1800 × 960。界面文字与细线由 GDI+ 抗锯齿输出，无低分辨率拉伸。
- 如果其他环境报 `Access denied`：确认请求了 UAC、没有其他控制中心占用，并用管理员运行 `galedeck-cli.exe doctor`；查看安全软件是否阻止隐藏子进程。权限失败会明确记日志，不偷偷切到模拟后端。

## 命令行客户端

发行包 `galedeck-cli.exe`；下文 `--simulate` 绝不碰硬件。**子命令在前，通用选项在后**；例如 `doctor --simulate`。若第一个参数是选项或没有子命令，入口按 GUI 启动。

```text
galedeck-cli status [--json] [--simulate] [--data-dir DIR]
galedeck-cli doctor [--simulate] [--data-dir DIR]
galedeck-cli scenario <gmode|balanced|quiet|saver> [--simulate]
galedeck-cli fan firmware | manual <cpu%> <gpu%>
galedeck-cli fan curve [--preset quiet|balanced|performance] [--duties a,b,c,d,e,f]
galedeck-cli power [show] | preset <quiet|balanced|gmode|saver> | set [选项]
galedeck-cli auto show | main <on|off> | game <on|off> | battery <on|off> | link <on|off>
galedeck-cli telemetry <on|off>
galedeck-cli rollback
galedeck-cli export [--output FILE.csv]
galedeck-cli version | help
```

```powershell
# 模拟自检与批处理，不触碰硬件
.\galedeck-cli.exe doctor --simulate --data-dir .\data
.\galedeck-cli.exe status --json --simulate
.\galedeck-cli.exe scenario gmode --simulate
.\galedeck-cli.exe rollback --simulate

# 真机（UAC 提升的终端）
.\galedeck-cli.exe doctor
.\galedeck-cli.exe power set --epp-ac 15 --boost-ac 4
.\galedeck-cli.exe fan manual 62 58
.\galedeck-cli.exe rollback
```

CLI 是短生命周期控制 / 诊断客户端：`scenario gmode` 会立即写 Custom 与两路 100%，但进程退出后没有周期保活，持续高速请让 **GUI 保持运行（可隐藏托盘）**。手动、曲线与自动规则的持续运行同理。托盘、自选文件对话框、游戏名单编辑集成在原生 GUI；INI 预设结构见 [docs/PROTOCOL.md](docs/PROTOCOL.md)。`status --json`、Worker Barrier 有序批量、CSV 十列格式均有单元 / 集成验证。

## 数据与恢复

默认目录 `%LOCALAPPDATA%\GaleDeck`，`--data-dir DIR` 可重定向。

| 路径 | 内容 |
| --- | --- |
| `config.ini` | v3 配置：托管开关、防抖、游戏名单、关闭到托盘、遥测、风扇模式（含 `extreme`）、曲线、手动、电源草稿与轮询周期 |
| `rollback.ini` | 首次改写前捕获的 profile、各扇 boost、AC/DC 电源设置，成功恢复后清除 |
| `telemetry\telemetry-YYYY-MM-DD.csv` | 按日追加的实时遥测；关闭记录开关可停 |
| `exports\galedeck-cli-*.csv` | `export` 即时导出；GUI「导出本次会话遥测 CSV」走保存对话框 |

- 恢复的是 GaleDeck 首次接管前的基线，不是出厂重置。恢复成功后保存的 `fan_mode` 回到固件托管，自动托管开关暂停（防止恢复后立刻又被规则切走），下次需要可在界面重新开启。
- **标题栏 X**：默认隐藏到托盘，后台继续；不是退出。右键托盘「交还固件并退出」或关闭驻留后 X，会排队 `QuitGracefully`，等待 Agent 恢复/释放并报告 `Stopped` 后销毁窗口；3 秒没有完成则强制退出作兜底。任务栏右键「关闭窗口」同样走此流程。
- **强制结束 / 断电 / 蓝屏 / 系统挂起**无法执行恢复。此时保活停止，但硬件可能保留最后档位或 boost，重新启动 GaleDeck 可在场景页恢复已有基线，或显式运行 rollback。G 退出后的 RPM 因惯性短暂保持高位是机械响应。

## 构建与测试

Windows 10/11 x64、Rust 1.82+、MSVC C++ Build Tools；验证环境 Rust 1.100.1，仅 `windows 0.62.2`，可用 Cargo 缓存离线构建。

```powershell
cargo fmt --check
cargo test --release --no-default-features   # 14 passed
cargo build --release                        # 默认 GUI，windows 子系统
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck.exe -Force
cargo build --release --no-default-features  # 控制台 CLI
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck-cli.exe -Force
cargo build --release                        # 再构建默认 GUI 为最终产物
Copy-Item target\release\galedeck.exe dist\GaleDeck\GaleDeck.exe -Force
```

两种构建共用目标文件名，每次构建后立即复制命名。`src/backend/awcc_bridge.ps1` 通过 `include_str!` 编译进 EXE，运行时以 UTF-16LE Base64 `-EncodedCommand` 传隐藏 PowerShell；`GALEDECK_AWCC_SCRIPT` 只给显式测试伪实现覆盖。单文件 GUI 发行不带脚本，完整 ZIP 带 GUI、CLI、脚本源副本、许可证、README、截屏与协议。

Release 验证：**14 项测试全部通过**（0 failed）。覆盖场景 / 手动 / 六点曲线插值边界 / 92°C 失效安全 / 配置往返 / 电源范围钳制 / Worker 批量顺序与十列 CSV 导出 / 内嵌 PowerShell 编码、G 双 100% 周期重写、夺回漂移 profile、切均衡停止、反馈阈值随固件额定与基线计算；以及真实 CLI `doctor --simulate`、`scenario gmode`、`rollback` 全链路和真机窗口、托盘退出、真实 GUI 反馈核验。

## 架构

```text
GaleDeck.exe（Win32 / GDI+ / Per-Monitor V2 / Shell_NotifyIcon / 自绘保存文件对话框）
   │ UI：绘制、命中、文本输入、发 Command；不直接写硬件
   ▼
Agent 单硬件线程 · 状态机 + 配置/预设/遥测
   场景 / 防抖托管 / 曲线 / G 100% 320ms保活 / RPM反馈核验 / 防过热 / 回滚 / 7200点 / CSV
   │ trait Backend
   ├─ MockBackend（确定性模拟，不触碰硬件）
   └─ RealBackend（Windows）
        ├─ Rust 原生：Power API、CPU 计数器、电池、前台进程、nvidia-smi
        ├─ 隐藏 PowerShell 5.1（CREATE_NO_WINDOW，无外部脚本）
        └─ System.Management → root\wmi:AWCCWmiMethodFunction（三个白名单方法）
```

- `windows-rs` 普通 COM 代理的 `ExecMethod` 在本机 AWCC ACPI 提供程序被拒 `0x80041003`，而 `System.Management` 的受保护 WMI 路径可读写。因此只有三个白名单方法走很薄的桥，其余全为原生 Rust。桥接无网络、无临时落盘、逐行 uint32、退出回收；健康检查可重启。
- 自动托管只在动作到期时写，防抖、手动优先、失败只记一次；手动/曲线仍保持 92°C 与失败回退。控制目标不谎称就是实际 RPM。
- 更深编码、预设字段、状态机与退出语义见 [docs/PROTOCOL.md](docs/PROTOCOL.md)。

## 兼容性与已知边界

- **已验证机型**：Dell G15 5520 / BIOS 1.44.0。其他 G 系列可能共享接口但 EC 档位、传感器映射、boost 与惯性不同。先 `doctor`，以 RPM 反馈与热工行为判断。非戴尔或固件不提供接口时真实 GUI 会提示后端初始化失败；`--simulate` 用于体验与开发。
- G 极速下目标持续 100%，但厂商闭环可能让实际 RPM 在不同负载、温度、固件下不一致；**无法通过 AWCC 的 add-on boost 接口强制保证一台机器始终精确等于额定 4800 RPM**。若本机固件限制一侧或长期远低于预期，UI 应显示告警，不鼓吹已经达到满转。高负载长期运行请先监控温度。
- 百分比目标 30–100% 是经验证范围，不是精确 RPM 标定。92°C 保护与缺失温度回退不会在 G 极速中主动降速，G 极速具有更高风险，请在接通电源且散热正常时按需使用。
- 自动规则只在 GaleDeck Agent 正常运行（含隐藏托盘）时有效。OS 挂起、进程被杀、固件失灵、安全软件拦截均可能使保证失效。
- 电源调校改当前活动电源方案，与厂商工具改同一项可能互相覆盖。CPU / GPU 指标口径与任务管理器可能略异，GPU 功耗来自 nvidia-smi；无 NVIDIA 工具不影响热策略。
- 跨更大范围型号矩阵、代码签名证书、安装器、云同步、GPU 超频不在 v0.3.0 范围。Windows 会对自己发布的 UAC 提示安全桌面，第三方程序无法绘制或隐藏它。

## 参与贡献与许可

欢迎提交其他游匣型号的 `doctor` 输出（先隐去个人与序列号信息）、温控能力、固件响应与界面改进。提交前运行 `cargo fmt`、Release 测试与构建。项目以 [GPL-3.0-or-later](LICENSE) 发布；GaleDeck 是独立社区项目，与 Dell / Alienware 无隶属或背书关系，不包含厂商二进制或反编译代码。

**GaleDeck** — 把性能调校交还给机器的主人。
