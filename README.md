# GaleDeck · 游匣性能中枢

面向 **戴尔游匣 G 系列** 笔记本的开源原生性能控制软件。GaleDeck 把固件热策略、双风扇直驱、Windows 处理器电源策略和 **NVIDIA 驱动级 GPU 频率加速**放进同一个中文界面，并保留六点温控曲线、自动场景、托盘常驻、反馈核验、预设与回滚。

> **v0.4.0 · 从散热控制走向真实性能调校**：G 极速不只把双风扇拉到 100%，还会通过 NVIDIA 管理库设置并回读 GPU 核心 / 显存频率偏移。界面可独立调校，退出 G 或正常退出程序时恢复原值。**本机 CUDA 12 秒满载实测，整数计算吞吐提升 20.9%。**

![GaleDeck v0.4.0 性能总览](docs/screenshots/home.png)

*上图由 v0.4.0 模拟后端生成，用固定场景展示版式，界面明确标注“模拟遥测 / 模拟后端”。真实硬件数据与实测见下文。*

原生 Rust + Win32 + GDI+，窗口程序约 **0.8 MB**。无 Electron、WebView2、.NET 桌面框架、内核驱动或 GaleDeck 系统服务。源码以 GPL-3.0-or-later 发布，Rust 侧仅依赖 `windows 0.62.2`；GPU 调频由系统 NVIDIA 驱动提供的 `nvml.dll` 完成，不附带厂商二进制。

## v0.4.0：性能层实际做了什么

| 用户问题 | v0.4.0 的答案 |
| --- | --- |
| 只调风扇不等于提升性能 | G 极速同时应用 Windows 激进 CPU 策略、双风扇 100% 直驱和 NVIDIA 核心 / 显存偏移；GPU 加速也可在「性能调校」独立应用。 |
| 开关写进去了，如何知道驱动接受？ | 每次应用先读驱动当前值，设置核心与显存后逐项回读，必须与请求完全一致；写显存失败会回滚已写的核心偏移并报告错误。 |
| 会不会一直留下超频？ | 首次改写前记录原始偏移。离开 G、关闭自动 GPU 调频、点击还原或通过托盘正常退出，都会写回基线并回读。手动独立应用的偏移保留到你关闭它或恢复基线。 |
| 预设能否影响新机器的 GPU？ | 新导出的预设包含 GPU 开关与偏移；导入仍需用户明确选择文件，首次应用仍捕获当前机器的基线。v0.3 旧预设缺少 GPU 字段时按关闭导入，避免无意开启超频。 |
| CPU 策略到底有没有大收益？ | 实测纯重载下 Windows 已能自行维持高频，调整电源策略没有可靠的大幅吞吐增益。因此不把 CPU 设置宣传为性能翻倍，主要可量化收益来自 GPU 驱动调频。 |

### 本机实测：GPU 核心 +120 MHz / 显存 +300 MHz

测试机 **Dell G15 5520，i7-12700H + RTX 3060 Laptop，Windows 11 26100**。使用独立 CUDA Driver API 整数计算基准（sm_86，180×256 线程，每线程 50,000 次迭代，运行 12 秒），分别采集 NVIDIA 时钟、功耗、温度与完成吞吐；对比期间没有同时运行其他重负载。

| 指标 | 原始偏移 0 / 0 | 核心 +120 / 显存 +300 MHz | 变化 |
| --- | ---: | ---: | ---: |
| 完成线程迭代吞吐 | 740.35 × 10⁹ 次/秒 | 894.98 × 10⁹ 次/秒 | **+20.9%** |
| 平均图形时钟 | 1,915.65 MHz | 2,047.36 MHz | +6.9% |
| 平均显存时钟报告值 | 7,001 MHz | 7,151 MHz | +150 MHz |
| 平均 GPU 功耗 | 114.70 W | 121.14 W | +6.44 W |
| 平均 GPU 温度 | 67.4°C | 64.5°C | 两次短测有差异，不据此承诺超频更凉 |

- 两组均处于 P0、GPU 利用率约 99%，基准完成量按实际启动的 kernel 与线程迭代计数，不以 GPU 利用率作为性能结论。
- 这是**固定工作负载、短时、单台机器**的结果，证明驱动偏移真实生效并能改善该计算负载的吞吐；不代表所有游戏帧率、所有显卡或长时间稳定性都按同比例提高。核心 / 显存体质、功耗墙、温度墙与驱动版本都会影响实际频率。
- 本机驱动报告可编辑范围更宽；GaleDeck 为界面与自动策略采用较保守范围：**核心 −100…+200 MHz，显存 −200…+600 MHz**。驱动接受并回读一致是应用成功的依据，不保证芯片始终锁定在该频率。
- 软件不写 GPU 电压、不提高功耗墙、不锁定频率、不修改 vBIOS；GaleDeck 保留的 CPU 电源策略也只调整 Windows 已公开的三个处理器设置。

![v0.4.0 真机：G 极速已应用 GPU 偏移并回读](docs/screenshots/live-tuning-gmode.png)

*真实硬件截图：G 极速下 Windows AC 策略为睿频 5 / EPP 0 / 上限 100%，右侧显示驱动回读核心 +120 MHz、显存 +300 MHz。独立 NVML 读取同样确认 +120 / +300；正常退出后再次独立读取为 0 / 0。*

## 功能地图

### 01 性能总览

- 当前实际场景、CPU / GPU 温度、实时风扇转速、处理器负载、独显功耗与供电状态一屏总览；趋势图支持温度、转速、负载。
- 场景卡只在 GaleDeck 确实接管时高亮；固件自发处于 Custom `0x00` 时显示中性的「固件自管」。G 卡仅在 `active_scenario=GMode` 时高亮，不把 legacy `0xAB` 或裸 Custom 误报成 G。
- G 极速的底部状态与散热页同步显示双扇反馈核验状态。

### 02 散热工坊

- **固件托管**、**智能曲线**（六节点、线性插值、内置安静 / 均衡 / 强劲）、**手动定速**（双路 30–100%）与 **G 狂暴满转**。
- G 使用 Custom `0x00` + 双路 100% 约每 320 ms 周期直驱，读取每路 RPM，以固件报告的额定上限与接管前基线核验预期提速。写入目标不冒充实测转速。
- 曲线 / 手动模式下任一有效热区达到 92°C，立即将双扇目标设为 100%；连续缺失温度或写入失败则交还固件。G 极速不做温度降速，软件保护依赖进程运行与固件响应。

![散热工坊](docs/screenshots/cooling.png)

### 03 场景中心

| 场景 | 固件热策略 | AC 接通电源 | DC 使用电池 | GPU 驱动偏移 |
| --- | --- | --- | --- | --- |
| **G 极速** | Custom `0x00` + 双风扇 100% 保活 | 睿频 5、EPP 0、上限 100% | 睿频 2、EPP 25、上限 100% | 开启自动 GPU 调频时应用已保存偏移，默认 +120 / +300 |
| **均衡** | Balanced `0xA0`（或固件回报的均衡 ID） | 睿频 2、EPP 25、上限 100% | 睿频 2、EPP 50、上限 100% | 离开 G 时还原；不应用超频 |
| **静音** | Quiet `0xA3`（不支持时回退均衡） | 睿频 0、EPP 55、上限 82% | 睿频 0、EPP 75、上限 72% | 离开 G 时还原；不应用超频 |
| **续航** | Power Saver `0xA5`（不支持时回退均衡） | 睿频 0、EPP 100、上限 80% | 睿频 0、EPP 100、上限 65% | 离开 G 时还原；不应用超频 |

- 固件 `0xAB` 仅作为探测能力元数据保留，不是 GaleDeck G 的写入目标。
- 自动托管总开关默认关闭，可分别开关游戏自动、离电自动续航、电源联动，配置防抖与前台 `.exe` 名单。规则只在 GaleDeck Agent 运行时生效，没有安装服务。
- 「恢复接管前状态」与 CLI `rollback` 按首次接管前的基线恢复热策略、风扇 boost、CPU 策略和 GPU 偏移。

![场景中心](docs/screenshots/scenarios.png)

### 04 性能调校：CPU + GPU

- 左列保留 Windows 活动电源方案的睿频模式、能效偏好 EPP、最大频率上限，AC / DC 独立草稿后应用；不新建电源方案。
- 右列是 **GPU 频率加速**：显示驱动支持状态、当前核心 / 显存偏移、G 自动应用开关、两条独立滑条、应用与还原按钮，以及本机实测证据。
- GPU 默认偏移核心 **+120 MHz**、显存 **+300 MHz**，`G 极速自动应用` 默认开启。可在 G 中单独关闭自动应用并立即恢复 GPU 基线，风扇保活不受影响；之后手动「应用 GPU 调频」仍可独立使用。
- 应用失败时保留驱动错误信息，不伪报成功；若驱动不可用，CPU 与散热控制继续工作。

![性能调校：CPU 与 GPU](docs/screenshots/tuning.png)

### 05 诊断与日志

- 展示型号、BIOS、管理员权限、热策略 / 电源 API、风扇与关联传感器、实时温度、运行日志与告警；CLI `doctor` 还报告 NVIDIA 驱动调频可读写状态与当前偏移。

![诊断与日志](docs/screenshots/diagnostics.png)

### 06 自动与预设

- 四个托管开关；自动切换要求上下文连续稳定默认 3 秒（可选 1 / 2 / 3 / 5 / 10 秒），到期只执行一次；当前上下文内手动选择优先，不被自动规则抢回。
- 游戏名单按前台 `.exe` 名匹配，忽略大小写、只取 basename、限制 120 字符；添加的文本仅作名单数据，不启动、不注入游戏进程。
- 标题栏关闭默认隐藏到托盘，采样、CSV、自动规则、风扇保活与 GPU 偏移继续运行。关闭驻留后 X 或托盘「交还固件并退出」走优雅退出，恢复接管前基线。
- 导出 `.galedeck.ini` 明文预设，含风扇、曲线、手动、电源草稿、GPU 开关与偏移、自动、防抖、名单和窗口偏好；不含机器身份、遥测历史或回滚快照。导入先校验版本、关键键与六节点曲线，再应用并保存。

![自动与预设](docs/screenshots/rules.png)

## 快速开始

1. 从 [Releases](https://github.com/Yzm889/GaleDeck/releases/latest) 下载 v0.4.0 独立版 `GaleDeck.exe`（约 0.8 MB），放到任意普通可写目录；无需安装或附带文件。
2. 直接双击 `GaleDeck.exe`，需要硬件写入时请求原生 UAC。只体验界面可运行 `GaleDeck.exe --simulate`，不请求提权也不写硬件。
3. 发行 GUI 为 Windows 图形子系统，AWCC 桥接脚本编译进 EXE，通过系统 Windows PowerShell 5.1 的 `System.Management` 在内存中隐藏运行；无需可见控制台、Python 或 .NET SDK。
4. 首次先看「诊断与日志」。均衡 / 静音用于验证；G 极速会同时应用激进 CPU 策略、双风扇 100% 与 GPU 偏移。建议先关闭其他厂商超频 / 调优模块，避免互相覆盖。
5. 结束保活与调频：托盘右键「交还固件并退出」，等待恢复基线并退出。X 默认只是隐藏到托盘；在「自动与预设」关闭驻留后 X 才直接退出。

完整 ZIP 另含同源的 `galedeck-cli.exe`。单独发布的 `GaleDeck.exe` 是图形程序，不向终端打印 CLI 输出。

## 真实硬件验收

### v0.4.0：GPU 调频、回读与退出恢复

- 研究阶段先验证真实可写接口：旧 NVAPI 私有写方法返回 `NVAPI_NOT_SUPPORTED`，最终采用 NVIDIA 管理库 `nvml.dll` 的 `nvmlDeviceGetClockOffsets` / `nvmlDeviceSetClockOffsets`，设置后逐项读取确认。
- 真机 CLI 闭环：`gpu set 120 300` 输出已应用并回读；独立探针读 GPC +120、MEM +300。`gpu off` 后独立读回 0 / 0。跨进程关闭时仍能找回首次记录的原始基线。
- 真机 GUI 闭环：v0.4.0 窗口程序以 G 极速运行，约 7 秒时独立探针读到 +120 / +300；截图见上方真机图；`--exit-after-ms` 正常退出码 0 后独立读回 0 / 0，回滚文件已清理。最终交付前真机偏移为 0 / 0，无遗留超频。
- 基准原始记录为研究用本地工具输出，CUDA 基准与 NVML 探针不随产品发行；上表是实际采集值，而非界面模拟数字。

### v0.3.0 保留：风扇直驱、反馈核验与托盘

![真机 G 模式的反馈核验](docs/screenshots/live-gmode.png)

- 真实后端 G 极速：Custom `0x00`，双路目标 100%，截图时 CPU 风扇 **4,228 RPM**、GPU / 系统风扇 **3,973 RPM**，显示「G 100%直驱 · 双扇提速已核验」。更长运行与高负载对照曾记录 4,500–4,830 RPM，不保证每个样本恰好等于额定 4800。
- 反馈阈值随固件上限与接管前基线计算：基线未接近上限时预期 `max(80% 上限, 基线 + 300 RPM)`；基线已超过上限 90% 时只要求不明显回落。约 8 秒后单边不足会显示实测峰值与告警。
- 真机托盘：`WM_CLOSE` 隐藏后进程、桥、CSV 与 duty 100/100 继续；恢复显示后数据延续；托盘退出共用路径后数秒内干净退出，固件重新托管、转速按惯性衰减。
- 自绘窗口 Per-Monitor V2，125% 缩放下文档图输出原生 1800×960；隐藏 PowerShell 无可见窗口。

## 命令行客户端

发行包 `galedeck-cli.exe`；`--simulate` 不碰硬件。**子命令在前，通用选项在后**。

```text
galedeck-cli status [--json] [--simulate] [--data-dir DIR]
galedeck-cli doctor [--simulate] [--data-dir DIR]
galedeck-cli scenario <gmode|balanced|quiet|saver> [--simulate]
galedeck-cli fan firmware | manual <cpu%> <gpu%>
galedeck-cli fan curve [--preset quiet|balanced|performance] [--duties a,b,c,d,e,f]
galedeck-cli power [show] | preset <quiet|balanced|gmode|saver> | set [选项]
galedeck-cli gpu [show]
galedeck-cli gpu set <core_mhz> <mem_mhz>
galedeck-cli gpu off
galedeck-cli auto show | main <on|off> | game <on|off> | battery <on|off> | link <on|off>
galedeck-cli telemetry <on|off>
galedeck-cli rollback
galedeck-cli export [--output FILE.csv]
galedeck-cli version | help
```

```powershell
# 模拟自检，不触碰硬件
.\galedeck-cli.exe doctor --simulate --data-dir .\data
.\galedeck-cli.exe status --json --simulate
.\galedeck-cli.exe gpu set 120 300 --simulate
.\galedeck-cli.exe gpu off --simulate

# 真机（UAC 提升的终端，会真实改写调校）
.\galedeck-cli.exe gpu show
.\galedeck-cli.exe gpu set 120 300
.\galedeck-cli.exe gpu off
.\galedeck-cli.exe rollback
```

CLI 是短生命周期控制 / 诊断客户端：`scenario gmode` 会写热策略与 CPU 策略，并按已保存的 GPU 设置应用偏移；`gpu set` 会立即写入 NVIDIA 驱动并保存偏好。**GPU 偏移由驱动保持，不会因 CLI 进程退出自动消失**；需要还原时运行 `gpu off`（关闭自动应用并恢复原始偏移）或 `rollback`（恢复全部基线），或者让 GUI 优雅退出。持续 G 风扇保活请让 GUI 保持运行。

## 数据与恢复

默认目录 `%LOCALAPPDATA%\GaleDeck`，`--data-dir DIR` 可重定向。

| 路径 | 内容 |
| --- | --- |
| `config.ini` | v4 配置：托管、防抖、名单、托盘、遥测、风扇、曲线、手动、CPU 电源草稿、GPU 开关与偏移、轮询周期 |
| `rollback.ini` | 首次改写前捕获的 profile、各扇 boost、CPU 策略与 GPU 原始偏移；成功恢复后清除 |
| `telemetry\telemetry-YYYY-MM-DD.csv` | 按日追加的实时遥测；关闭记录开关可停 |
| `exports\galedeck-cli-*.csv` | `export` 导出；GUI 本次会话 CSV 走保存对话框 |

- 恢复的是 GaleDeck 首次接管前的基线，不是出厂重置。v0.3 的旧回滚日志不含 GPU；升级后若检测到有效 NVIDIA 设备，会在首次改写 GPU 前把当时驱动值补记为原始基线。恢复成功后风扇回到固件托管、自动托管暂停，下次需要可重新开启。
- **X 隐藏**时 Agent、保活与 GPU 偏移都继续；**托盘退出**会排队 `QuitGracefully`，恢复基线、报告 `Stopped` 后销毁窗口，3 秒兜底。
- 强制结束、断电、蓝屏或系统挂起不能执行恢复；硬件或驱动可能保留最后值。重新启动 GaleDeck 可用 `rollback` / 恢复接管前状态，或 `galedeck-cli.exe gpu off` 交还 GPU 原始偏移。G 退出后的高转速可能只是机械惯性。

## 构建与测试

Windows 10/11 x64、Rust 1.82+、MSVC Build Tools；验证环境 Rust 1.100.1，可用 Cargo 缓存离线构建。运行时 GPU 功能需支持相应 NVML 入口的 NVIDIA 驱动；其他设备上显示不可用。

```powershell
cargo fmt --check
cargo test --release --offline --no-default-features   # 16 passed
cargo build --release --offline                        # 默认 GUI，windows 子系统
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck.exe -Force
cargo build --release --offline --no-default-features  # 控制台 CLI
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck-cli.exe -Force
cargo build --release --offline                        # 再构建默认 GUI 为最终产物
Copy-Item target\release\galedeck.exe dist\GaleDeck\GaleDeck.exe -Force
```

两种构建共用目标文件名，每次构建后立即复制命名。`src/backend/awcc_bridge.ps1` 通过 `include_str!` 内嵌；`GALEDECK_AWCC_SCRIPT` 只给显式测试覆盖。完整 ZIP 带 GUI、CLI、脚本源副本、许可证、README、截图与协议。

Release 验证覆盖场景、曲线边界、92°C 失效安全、配置往返、CPU 范围、Worker 顺序与 CSV、内嵌桥、G 双路周期重写与漂移取回、RPM 阈值、自动防抖与手动优先、预设导出导入及坏文件拒绝、GPU 生命周期（G 自动应用、离开 G 还原、手动独立应用、越界拒绝、优雅退出恢复、保留用户开关）、旧预设不自动开启 GPU 调校。另有真机 CLI、GUI 截图、托盘退出、驱动独立回读与 CUDA 基准验收。

## 架构

```text
GaleDeck.exe（Win32 / GDI+ / Per-Monitor V2 / Shell_NotifyIcon / 原生文件对话框）
   │ UI：绘制、命中、文本输入、发 Command；不直接写硬件
   ▼
Agent 单硬件线程 · 状态机 + 配置/预设/遥测 + 基线回滚
   场景 / CPU 策略 / 防抖托管 / 曲线 / G 100% 320ms保活 / RPM核验 / GPU 偏移 / 防过热 / CSV
   │ trait Backend
   ├─ MockBackend（确定性模拟，不触碰硬件）
   └─ RealBackend（Windows）
        ├─ Rust 原生：Power API、CPU 计数器、电池、前台进程、nvidia-smi
        ├─ 动态加载 nvml.dll → Get/SetClockOffsets + 逐项回读
        ├─ 隐藏 PowerShell 5.1（CREATE_NO_WINDOW，无外部脚本）
        └─ System.Management → root\wmi:AWCCWmiMethodFunction（三个白名单方法）
```

- 厂商 AWCC ACPI 提供程序对普通 `windows-rs` COM 代理返回拒绝，因此只有三个白名单方法走薄桥；其余原生。桥无网络、无临时落盘、退出回收。
- GPU 调频独立于遥测：驱动偏移失败只报告并阻止伪成功，不阻断双风扇策略；已写的部分偏移会尽力回滚。CPU、风扇、GPU 各自按实际回读 / 遥测显示状态。
- 更深协议、NVML 结构、预设字段与状态机见 [docs/PROTOCOL.md](docs/PROTOCOL.md)。

## 兼容性与已知边界

- **已验证机型**：Dell G15 5520 / BIOS 1.44.0 / RTX 3060 Laptop / 测试时 NVIDIA 驱动 621.47。其他 G 系列 EC 档位、传感器与 boost 可能不同；非戴尔机器或缺少 AWCC 时真实 GUI 会报后端初始化失败，`--simulate` 可用于体验。
- **GPU 调频仅 NVIDIA NVML 路径**：驱动或设备不支持时 UI 显示不可用，CPU / 风扇继续工作。驱动可能因功耗、温度、负载、游戏或驱动策略动态调整实际频率；回读证明偏移被接受，不等同于持续锁定或所有应用提速。软件不提供 AMD / Intel GPU 调频、电压、功耗墙、锁频或 vBIOS。
- 自动游戏的 G 仅在接通电源时触发；手动进入 G 或在「性能调校」独立应用 GPU 偏移时会按请求生效，不因电池状态自动取消，建议接通电源时使用。
- 超频收益与稳定性取决于单卡体质、散热与负载。本机短测的整数吞吐提升和温度读数不保证复制到其他机器或长时间游戏。出现驱动重置、花屏、异常高温或不稳定时，立即用界面关闭 / `gpu off` / `rollback` 还原；不要用其他超频工具同时改相同偏移。
- G 目标持续 100%，但厂商闭环可能令实际 RPM 随负载 / 固件不同；核验是提速反馈阈值，不保证每台机器始终精确 4800 RPM。G 不因温度降速；高负载请监控温度与噪声。
- 自动规则、托盘保活与温度保护仅在 Agent 正常运行时有效；OS 挂起、进程被杀、固件失灵或安全软件拦截可使保证失效。92°C 保护与缺失温度回退不适用于 G 极速主动降速。
- Windows 电源设置与厂商工具可能互相覆盖；CPU / GPU 指标口径与任务管理器可能略异，GPU 功耗遥测来自 `nvidia-smi`。CPU 纯重载实测说明：Windows 的默认激进调度已能自动维持高频，电源调校的实际吞吐收益依设备与负载而变。
- 跨更大范围型号矩阵、代码签名证书、安装器、云同步不在当前范围。Windows 对自己的 UAC 安全桌面负责，第三方程序无法绘制或隐藏它。

## 参与贡献与许可

欢迎提交其他游匣型号的 `doctor` 输出（隐去个人信息）、温控能力、固件响应、GPU 驱动兼容与界面改进。提交前运行 `cargo fmt`、Release 测试与构建。项目以 [GPL-3.0-or-later](LICENSE) 发布；GaleDeck 是独立社区项目，与 Dell / Alienware / NVIDIA 无隶属或背书关系，不包含厂商二进制或反编译代码。

**GaleDeck** — 把性能调校交还给机器的主人。
