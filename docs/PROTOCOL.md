# GaleDeck 技术说明：AWCC 桥接、NVML 调频、控制编码与状态机

这份文档记录 GaleDeck v0.6.2 实现所依赖的接口、协议边界和关键设计取舍，方便其他游匣型号适配与审阅。v0.5 在原有五档热策略、CPU 电源与 NVML 调频之上加入五场景模型和智能闭环；v0.6 将原生界面统一为克制的工程仪表风格；v0.6.1 增加内嵌应用图标与托盘注册重试；v0.6.2 增加 GUI 单实例所有权与重复启动提示，底层 AWCC 行协议与调校语义未变。

## 1. 为什么需要一层很小的托管桥接

戴尔 G 系列的 AWCC 热接口由 ACPI-WMI 提供程序 `AWCCWmiMethodFunction` 暴露，实例通常为：

```text
AWCCWmiMethodFunction.InstanceName="ACPI\PNP0C14\AWCC_0"
```

在 G15 5520 上，Rust 侧用 `windows` crate 打开 `root\wmi`、找到实例、准备输入参数均正常，但调用 `ExecMethod` / `Thermal_Information` 返回 `0x80041003`（Access denied）。同一时刻，.NET `System.Management.ManagementObject.InvokeMethod` 正常。查阅 .NET 的 `ManagementObject` 实现可见它通过受保护的 `WmiNetUtilsHelper` / `IWbemServices` 路径调用方法，而非普通应用侧 COM 代理。

因此 GaleDeck 采用混合边界：

- **Rust 原生**：UI、状态机、Windows Power API、性能计数器、nvidia-smi、动态加载的 NVIDIA NVML 驱动调频、文件与遥测。
- **随 GUI 存活的隐藏子进程 `powershell.exe -NoProfile -NonInteractive`**：以 `CREATE_NO_WINDOW` 启动，只加载系统自带的 `System.Management`，保持一个 WMI 实例，按行转发三个白名单方法。无网络、无独立脚本文件。它是后台桥接进程，不是用户看到的控制台窗口；程序退出时由 Rust `Drop` 回收。

v0.2.1 起，`awcc_bridge.ps1` 在编译时通过 `include_str!` 内嵌到可执行文件，运行时编码为 PowerShell `-EncodedCommand` 所需的 UTF-16LE Base64 参数直接传给隐藏子进程，不在共享临时目录或其他位置落地脚本。独立 `GaleDeck.exe` 无需附带脚本文件。`GALEDECK_AWCC_SCRIPT` 仅作为显式测试覆盖入口；生产路径不使用它。

## 2. 行协议

编码 UTF-8 / ASCII，一行一个请求或应答，父进程串行读写：

```text
# 子进程启动后只输出一次
READY AWCCWmiMethodFunction.InstanceName="ACPI\PNP0C14\AWCC_0"

# GaleDeck → bridge
<MethodName> <arg2 十进制无符号 32 位整数>\n

# bridge → GaleDeck
OK <argr 的 8 位十六进制>\n
ERR <原因>\n
```

允许的方法只有 `Thermal_Information`、`Thermal_Control`、`GetFanSensors`。参数必须严格解析为 `uint32`，方法名不在白名单直接拒绝。PowerShell 侧对每次调用：

```powershell
$in = $awcc.GetMethodParameters($method)
$in['arg2'] = $arg
$out = $awcc.InvokeMethod($method, $in, $null)
```

读不到子进程输出、子进程意外退出、返回非 `OK` 都向上返回错误；Rust 的 `Drop` 终止并回收子进程，不留孤儿 PowerShell。桥接初始化时使用与 firmware 无关的只读信息，不探测写。

## 3. 固件方法与参数编码

以下为 G15 5520 上观测/验证的编码，其他型号应以 `doctor` 枚举结果为准。

### 3.1 `Thermal_Information`

`arg2` 低 16 位选择信息类，高 16 位常用于传传感器/风扇 ID 或枚举下标。

| `arg2` | 含义 | G15 5520 示例 |
| --- | --- | --- |
| `0x02` | 能力位图：fan 数 / sensor 数 / unknown 数 / profile 数，各占一字节 | `0x04000202` → 2 风扇、2 传感器、0 unknown、4 档 |
| `0x03 \| (idx << 8)` | 第 `idx` 个资源 ID；依次排列 fan、sensor、unknown、profile | idx 0..7 → `50, 51, 257, 262, 0xA0, 0xA1, 0xA5, 0xA3` |
| `0x04 \| (sensor << 8)` | 传感器摄氏温度 | 257 → 67°C，262 → 46°C（随负载变化） |
| `0x05 \| (fan << 8)` | 风扇实测转速 RPM | 50 → 约 1706，51 → 约 1607；进入 G 后上升 |
| `0x06 \| (fan << 8)` | 读取风扇占空比（可选能力） | 本机返回 `0xFFFFFFFE`，视为不支持，UI 显示目标估算而非伪造实测 |
| `0x09 \| (fan << 8)` | 固件报告的风扇额定最高 RPM | 两路均为 `4800`；`probe` 只接受 2000–12000，缓存到 `FanInfo.max_rpm`，不增加稳态轮询 |
| `0x0A` | 固件均衡档 ID | `0xA0` |
| `0x0B` | 当前生效热策略 ID | `0xA0` / `0xAB` 等 |
| `0x0C \| (fan << 8)` | 风扇 boost / 百分比 | 50 → 约 54，51 → 约 34（随策略变化） |

`0xFFFFFFFF`、`0xFFFFFFFE` 为哨兵值；温度读数过滤到 `< 200°C`，boost 过滤到 `<= 100`。越界枚举遇到哨兵立即停止。boost 是可被固件回调的附加量，不能当成稳定的绝对占空比或最终 RPM。

`GetFanSensors`：`0x01 | (fan << 8)` 返回关联数量，`0x02 | (fan << 8) | (i << 16)` 返回第 i 个关联传感器 ID。本机固件未返回有效关联，映射为空；此时曲线对两路风扇统一按所有热区最高温度计算，属于保守策略。

### 3.2 `Thermal_Control`

| `arg2` 位域 | 操作 | 示例 |
| --- | --- | --- |
| `0x01 \| (profile << 8)` | 激活固件热策略 | `0xA0 → 0xA001=40961` 均衡；`0xAB → 0xAB01=43777` G 模式；`0x00 → 0x0001` Custom |
| `0x02 \| (fan << 8) \| (percent << 16)` | 在 Custom 策略下设置风扇 boost 百分比 | fan 50、60% → `0x3C3202` |

返回 `0` 为成功。Rust 再次验证 profile ID、fan ID（49–99）与百分比上限，防止越界值到达 EC。并非所有型号都允许手动 boost；固件拒绝时，工作线程记录错误并回退固件托管。

### 3.3 档位 ID

```text
0xA0  均衡 Balanced
0xA1  均衡高性能 Balanced Performance
0xA3  安静 Quiet
0xA5  低功耗 / 续航 Power Saver
0xAB  G Mode（可能不出现在枚举结果中）
0x00  Custom（接管风扇曲线的中间状态）
```

`ScenarioId::awcc_profile` 会把不支持的普通档位回退到均衡，但 `GMode` 返回 `Some(0x00)`：这是 GaleDeck G 极速的有效运行时策略，不是固件枚举出来的 G Mode。`caps.gmode_profile` 仍可记录探测到的 `0xAB`，仅作能力元数据，不是 GaleDeck G 极速的写入值。G 系列识别不依赖写探测：读取 `HKLM\HARDWARE\DESCRIPTION\System\BIOS` 的 `SystemProductName` / `SystemFamily`，后者规范化为纯大写字母数字，所以 `GSeries`、`G Series`、`G-Series` 均可识别。

### 3.4 G 极速：为什么是 Custom 0x00 + 双 100% 保活

在 G15 5520 上只激活 `0xAB` 并不等于双扇满转：轻载历史与复测均在约 1500–2200 RPM，固件 boost 还会自行下降。仅写一次 100%（甚至写 255）后 boost 很快衰减，RPM 只有短时上冲。即使在 `0xAB` 下每约 0.8 秒重写双 100%，也观察到一路高、一路跌至约 1500 RPM，CPU boost 被固件下调，不能可靠维持对称满转。

最终采用的已验证路径：

1. `Thermal_Control(0x0001)` 激活 Custom `0x00`；
2. 对每路风扇计算 `(fan_id, 100)`，逐路发送 `Thermal_Control((fan_id << 8) | (100 << 16) | 0x02)`；
3. Agent 在 `FanMode::Extreme` 时每约 **320 ms** 重试/重写双路 100%，不做普通 1200 ms 节流，也不因 `targets == last_applied` 跳过；若读到 profile 被改走则先取回 `0x00`；
4. 每次写入错误记日志并回退固件；`Owned/active_scenario` 只由实际状态机设置，UI 展示 `G 狂暴`、目标 `100%/100%` 与实测 RPM。

真实固件与原生窗口 Release EXE 在早先较长运行中曾抓取到双目标 100%、约 4,500–4,830 RPM；v0.3.0 收紧反馈后的真实 GUI 回归在接近空载、仍加速时读到 4,228 / 3,973 RPM。百分比是写入目标，RPM 才是反馈；不同固件 / 负载 / 温度下不保证每个采样恰好为额定 4800。保活停止后转速因惯性短时保持，boost 与目标最终回落；新启动的只读 UI 会显示「固件托管」而非伪称仍由 GaleDeck 接管。

### 3.5 RPM 反馈核验（不把写入目标当成结果）

- `Agent` 在进入 G 极速时记录每路接管前基线 `baseline_rpm`，之后维护本轮观察峰值。读数缺失或固件不支持上限时采用保守可用信息，不虚构额定值。
- `required_fan_rpm(baseline, Some(ceiling))`：`ceiling` 只接受 `2000..=12000`；若 `baseline >= 90% ceiling`，预期为基线向下 5% 的容差，即不要求已经贴近额定的风扇再“涨 300”；否则预期 `max(80% ceiling, baseline + 300)`。没有有效上限时退为 `baseline + 300`。实际实现用整数运算并饱和处理，避免恶意 WMI 极端值溢出。
- 进入后约 8 秒核验：每路当前或峰值达到预期则 `fan_verified=true`、`fan_alert=None`，界面称「双扇提速已核验」。若任一低于预期，`fan_alert=Some(说明)`，包含基线与实测峰值、预期，界面标题变红橙色，散热页顶部显示告警。此结论是“该路已对 100% 目标作出预期幅度的提速响应”，不是“实际 RPM 必然等于额定最大值”。
- 寄存器 boost（`0x0C`）是可被固件接管的附加量，不能替代 RPM 作为结果；本机也不支持读回绝对占空比（`0x06` 返回哨兵）。UI 的实时绿条与目标只是软件请求；RPM、上限与核验状态均来自遥测。
- 核验不是温度保护。G 模式不因温度降速；92°C 失效安全用于智能闭环与手动模式。每路缺失读数的故障不会伪造成功，遥测/写入错误另按原策略处理。

## 4. Windows 处理器电源策略

原生调用 `PowerGetActiveScheme`、`PowerRead/Write{AC,DC}ValueIndex`，最后 `PowerSetActiveScheme` 刷新。修改三个 `SUB_PROCESSOR` 设置：

```text
PERFBOOSTMODE    be337238-0d82-4146-a960-4f3749d470c7  睿频档
PERFEPP          36687f9e-e3a5-4dbf-b1dc-15eb381c6863  能效偏好
PROCTHROTTLEMAX  bc5038f7-23e0-4960-96da-33abaf5935ec  最大频率上限
```

Rust 侧 `PowerSettings::clamped` 幂等收敛范围，`rollback.ini` 只保存 GaleDeck 会写的字段。场景选择器同时决定 AC 与 DC 两组值，`power_link` 关闭时切换热场景不会覆盖手动调校的电源草稿。

实测边界：在同一台 i7-12700H 上，自写 20 线程整数基准下，激进 AC 策略与原厂均衡策略的纯重载吞吐差在测量波动内，默认调度已经能维持高频。因此 CPU 电源项是可控的系统调校能力，不把它当作可靠的吞吐倍增器；可量化收益来自下一节的 GPU 驱动偏移。

### 4.1 NVIDIA GPU 驱动偏移（NVML）

- 由 `src/backend/nvml.rs` 在运行时动态加载系统 `nvml.dll`，解析 `nvmlInit_v2`、`nvmlDeviceGetHandleByIndex_v2`、`nvmlDeviceGetClockOffsets`、`nvmlDeviceSetClockOffsets`、`nvmlShutdown`；没有编译时链接或随包二进制。初始化失败保留原因，trait 默认返回不支持，UI 与 `doctor` 显示状态，不阻断 AWCC 热策略。
- `ClockOffset` 为 `#[repr(C)]`：`version:u32=0x01000018`（24 字节结构加版本）、`clock_type:i32`（GPC=0、MEM=2）、`pstate:i32=0`（P0）、`offset_mhz:i32`、`min_mhz:i32`、`max_mhz:i32`。Get 读取范围与当前值，Set 写目标；每次操作使用有效句柄，关闭后重新初始化会重新枚举。
- 本机 RTX 3060 Laptop 驱动报告范围 GPC −1000…+1000、MEM −2000…+6000 MHz；产品保守范围核心 −100…+200、显存 −200…+600，默认 +120 / +300。这些是驱动时钟偏移，不是 GPU 电压、功耗墙、频率锁定或 vBIOS 修改。旧 NVAPI 私有写接口在本机返回 `NVAPI_NOT_SUPPORTED`，未用于产品。
- 写入先读取 previous，再写 GPC 与 MEM；设置后逐项回读并与请求精确比较。若显存写入失败或任一回读不符，尽力写回 previous 并报错；绝不把 Set 返回成功单独当成已生效。成功后才更新 `current/requested/enabled/applied` 与持久偏好。
- 本机真实 12 秒 CUDA sm_86 整数计算基准：原始 0/0 为 740.35×10⁹ 迭代/秒、平均图形时钟 1915.65 MHz；+120/+300 为 894.98×10⁹、2047.36 MHz，吞吐 **+20.9%**，平均功耗 114.70→121.14 W。短时单机单负载结果，不外推为所有游戏帧率或所有显卡的保证。

### 4.2 五场景与智能闭环

`ScenarioId::{Quiet, Balanced, GMode, Smart, Manual}` 是产品五场景，`Custom` 只作为内部固件热策略值。`awcc_profile`：Quiet→`0xA3`（不支持回退均衡）、Balanced→固件均衡、GMode/Smart/Manual→`0x00`；`FanMode` 对应 `Firmware/Adaptive/Manual/Extreme`，其中 `Adaptive` 是智能闭环，旧 `curve` 是兼容别名。`ScenarioId::power`：G 为 boost 5 / EPP 0 / max 100；正常为 2 / 25 / 100；静音为 0 / 55 / 82；智能日常档与手动为正常值（AC；DC 完整值见 `domain.rs`）。`power_link=false` 时场景切换不写 CPU 电源策略。

智能控制律在 `src/smart.rs` 的 `SmartController`，不访问硬件，所有输入由 Agent 传入：

- 负载需求 `demand=max(CPU%, GPU%)`，任一缺失按 0；先平滑 `load += (demand-load)*(1-exp(-dt/1.5))`，`dt` 限制在 0…5 s。前馈 `floor=round(clamp(30+0.60*load,30,90))`。温度曲线先按每个风扇的控制热区插值，并应用 92°C 硬下限；目标 `desired=max(曲线占空比,floor)`，钳制 30…100。
- 目标高于当前输出则立即上升；低于当前输出则每实际秒最多下降 `1.5` 个百分点，并不得低于 `desired`。第一采样 `dt=0` 不虚增降速量；占空比按四舍五入写回 u8。实际 EC 写入还受 Agent 的 `SMART_PUMP_WAIT_MS=500 ms` 节流与上次已写目标去重约束，控制律的目标不是保证每 500 ms 都变化。
- 性能档状态机独立于风扇：进入条件为 `on_ac && !thermal_hold && load>=70 && high_for_s>=2.5`，且持续期间条件消失会重置确认计时。进入后保持，直到 `!on_ac || thermal_hold || load<45` 立即退出。`max_temp>=88°C` 置 `thermal_hold`，只有 `max_temp<=82°C` 才清；解除后要重新完成 2.5 s 高负载确认。
- `performance_changed` 仅在边沿为 `Some(true/false)`。Agent 的 `apply_smart_tier` 在 `power_link=true` 时向 Backend 写 G 或正常的 AC/DC 完整策略，成功后更新 `power/cfg.power_tuning`；在 `gpu_tuning=true` 且进入时调用 `apply_gpu_tuning` 申请已保存偏移并回读，退出时调用 `release_gpu_offsets`。各写入独立校验并记 Warn，GPU 不可用或失败不撤销已经成功的风扇控制；`performance` 是控制请求档位，GPU 是否真正生效以 `GpuTuning.applied/current/error` 为准。保存配置失败也只告警，不伪称硬件未写入。
- `SmartStatus` 暴露平滑负载、前馈占空比、performance、waiting 与中文原因，进入 GUI Snapshot 的 `smart` 字段。`run_fan_policy` 仍负责 92°C、温度缺失、Custom 取回、冷却节流与写入失败回退；`fallback_firmware` 与离开智能模式清空 `smart_status/last_smart_at`。每次进入智能模式由 `activate_scenario` 新建控制器并 `reset(&base,demand)`，从日常档重新观察，不继承上一次高温保持或确认计时；首次状态以 `dt=0` 计算，随后按真实经过时间更新。
- 真机 v0.5 纯 CUDA 负载下观察到约 5.3 s 起驱动回读 +120/+300 并持续到负载结束；负载停止约 3 s 后偏移回到 0/0，而 GUI 仍运行。CPU+GPU 同时满载达到 88°C 时退到日常档、偏移归零，风扇仍由前馈保持在约 90% 目标。该实验验证了策略响应，不构成所有游戏/机器的收益保证。

## 5. 工作线程与安全状态机

```text
Command::{Tick, SetScenario, SetFanMode, SetManualFans{cpu,gpu},
          SetCurve{duties,name}, SetAuto{enabled,game,battery},
          SetPowerLink, ApplyPower, SetTelemetry, SetCloseToTray,
          SetAutoDelay, AddGame{name}, RemoveGame{name},
          ApplyGpuTuning{enabled,core_mhz,mem_mhz},
          ImportPreset{path}, ExportPreset{path}, Refresh, Restore,
          ExportCsv{path}, Barrier{id}, QuitGracefully, Shutdown}
Event::{Snapshot, Log, Fatal, Barrier, Stopped}
```

- GUI 只负责绘制与发命令；模拟和真实模式共用同一引擎和 `Backend` trait。
- 启动时探测能力与采样，不把「可调用 `Thermal_Information`」误当成「可写任意风扇」。
- 首次真实写操作前 `ensure_rollback` 保存原 profile、各风扇 boost（若可读）和电源设置，落盘成功后才继续。
- 场景切换顺序：保存基线 → 写热策略 → 写电源与 GPU 申请（仅 G / 智能高性能档）；部分失败时记录实际状态并允许回滚，UI 以最新遥测为准而非乐观显示。
- 智能闭环/手动模式：
  - 每次采样后根据热区计算目标；
  - 任一热区 `>= 92°C` 则全部风扇目标 100%，无需等待常规冷却时间；
  - 常规目标周期写入间隔至少 1200 ms，目标未变化不重复写；
  - 连续两次无有效温度 → 交还固件；
  - 写入错误 → 交还固件；
    - 外部程序改走 profile → 尝试恢复 Custom 并记日志。
    - 每次实时手动调整是显式用户动作，可以直接写目标；批量命令（如 GUI 拖动结束）在工作线程串行合并执行。
- G 极速（`FanMode::Extreme`）：每约 320 ms 保活两路 100%，无视普通节流与相同目标跳过；采集 RPM 并更新 3.5 的核验状态；切换均衡停止直驱并交还固件。回归测试 `g_extreme_reapplies_full_fans_and_recovers_drift` 与 `fan_feedback_threshold_scales_with_advertised_ceiling` 覆盖持续重写、夺回漂移 profile、切回均衡与阈值计算。
- **自动托管**：总开关 `auto_enabled=true` 才运行。每轮先读系统状态，形成上下文键 `(on_ac, game_hit, saver_demand)`；`game_hit` 仅在 AC、`auto_game` 且当前前台进程名匹配名单，`saver_demand` 仅在电池且 `auto_battery`。期望动作为：AC+命中游戏→GMode；否则电池且 `auto_battery`→Smart；否则 AC→Balanced；电池且不启用离电自动→不动硬件。`aligned` 要求场景已是期望且 G 为 Extreme、其他为 Firmware，已正确手调则不写。
  - 上下文键改变后记录 `auto_pending_since`，界面可显示剩余毫秒；在 `auto_delay_ms` 内不写 EC。键恢复或对齐则取消 pending；同一个键到期只消费一次；动作失败也只记一次，不会规律性重试刷写。
  - 手动 `SetScenario` / 手切曲线等显式动作把 `last_rule_key` 设为**当前**上下文键，因此当前上下文内不被自动规则抢回。只有供电、游戏命中或托管开关构成新键后才重新评估。关闭 `auto_enabled` 清 pending，不覆盖用户当前硬件状态。
  - 自动更改也走 `activate_scenario`，首次接管前照常保存基线、失败回退并记日志；不安装守望进程或服务。
- 遥测历史固定上限 7200 点；采样默认 1000 ms，可在 `config.ini` 调整。遥测记录失败不会阻塞硬件控制。`close_to_tray` 只是 UI 退出策略，不作用于 Agent 的常规 Tick。
- `Barrier` 使 CLI 的批量命令有确定完成顺序，例如 CLI 单独进程执行动作后读取快照再退出。
- `QuitGracefully` 是显式退出语义：在硬件线程内调用恢复/交还流程，清理基线与保活，发出最终快照与 `Event::Stopped`，随后线程结束。普通 `Shutdown` 与 Drop 只是尽力关闭通道，不承诺恢复。

### 5.1 GPU 调频状态机与回滚

- `GpuTuning` 保存 `supported/current/requested/enabled/applied/error`；`gpu_base` 是本次会话的原始偏移。启动读取现有回滚日志：含有效 `gpu_valid` 时以日志原始值为基线，否则以当前驱动值为基线。v0.3 的旧日志没有 GPU 字段，升级时若设备支持则把当前值补写为原始基线；若 `applied = (原始基线 != 当前值)`，新进程能识别未还原的偏移并执行恢复，不把已超频状态误记为原厂。
- `ensure_rollback` 在首次真实改写前保存原始 profile、风扇 boost、CPU 策略及 GPU 基线；保存成功才写。`apply_gpu_tuning(enabled, core, mem)`：关闭时还原 `gpu_base` 并清 applied；还原失败保留 enabled 与错误，防止伪称已关闭。开启时验证保守范围、确保回滚日志、调用后端写入并回读确认，成功后持久保存开关与目标偏移；失败记录错误，不更新为已生效。
- 进入 G 极速且 `gpu_tuning=true`：在热策略成功后应用保存的核心 / 显存偏移；GPU 失败只追加警告，不回滚风扇或阻断 G，也不假报生效。关闭自动应用（`gpu_tuning=false`）时保持 G 风扇，但立即还原 GPU 基线。离开 G 到其他场景或手动风扇模式、固件回退时调用 release，成功记录还原，失败保留错误与可恢复基线。
- `ApplyGpuTuning{enabled:true}` 是显式手动应用，可独立于 G 使用；偏移会保持到关闭自动应用、切换离开 G、rollback 或 GUI 优雅退出。CLI 普通 Shutdown 不恢复，所以 GPU 设置跨进程保持是明确设计；`gpu off` 或 `rollback` 负责还原。成功恢复基线后清回滚文件。

### 5.2 配置、名单与可移植预设

- `Config` 以手写 INI 持久化，配置文件头部 `v5`，旧 v4/v3 配置仍按相同键读取。默认 `close_to_tray=true`、`auto_enabled=false`、`auto_game=true`、`auto_battery=true`、`power_link=true`、`auto_delay_ms=3000`、`telemetry_log=true`、`poll_ms=1000`、`fan_mode=firmware`、`curve_name=正常`、`gpu_tuning=true`、`gpu_core_mhz=120`、`gpu_mem_mhz=300`。`fan_mode=smart|adaptive|curve` 统一解析为 `FanMode::Adaptive`，保存写 `smart`；旧曲线名「均衡」迁移为「正常」。范围：防抖 500–30000 ms、轮询 500–5000 ms、手动 30–100%、GPU 保守范围见 4.1。
- 默认游戏名单即 README 第 06 节列出的 9 个常见前台 `.exe`。`add_game` 只取最终 basename、长度 ≤120、必须 `.exe` 结尾、不能含逗号 / 控制换行 / `=`；忽略 ASCII 大小写去重。`remove_game` 忽略大小写移除。输入只作为数据保存和比对，不启动、不注入任何游戏进程。
- `export_preset(path)` 写 UTF-8/ASCII 可读配置，头部 `# GaleDeck preset v1` 与 `preset_version=1`。导出字段为风扇模式、GPU 自动开关与核心 / 显存偏移、曲线名与六节点、手动目标、`power_tuning`、AC/DC 草稿、自动/电源联动、遥测与托盘偏好、防抖、轮询、游戏名单。不导出回滚快照、CSV 历史、机器身份、管理员信息。
- `import_preset(path)` 仅在用户通过原生文件选择器确认文件后发送：要求版本头与核心键（`fan_mode,curve,manual_cpu,manual_gpu,power_epp_ac` 等），解析为草稿，检查曲线正好 6 节点，范围钳制；无效输入报错并且不改当前配置/硬件。v0.3 旧预设缺少 `gpu_tuning` 时按关闭导入并把偏移归零，避免无意启用超频；新导出总含 GPU 字段。有效后应用到运行配置并保存为当前配置；若调校需要写硬件，首次写入仍按原规则捕获机器基线。文件选择器只返回本地路径，解析器不执行 INI 中的任何代码、不联网、不跟随任意脚本字段。
- `export_csv` 写到显式选择路径或 CLI 默认导出目录。GUI 导出本次会话不改变“自动按日追加”开关。写配置采用先写临时文件再替换的稳妥方式；恢复后清理 `rollback.ini`。

## 6. 界面实现

纯 Win32 + GDI+，无 WebView：

- 默认编译为 Windows GUI 子系统，启动不分配可见控制台；非模拟且未提升时用 `ShellExecuteW("runas")` 提权并保留 Unicode 参数，UAC 取消则给出原生错误提示。CLI 以 `--no-default-features` 从同一源编译。
- **单实例所有权（v0.6.2）**：`src/gui/instance.rs` 使用当前会话命名内核互斥量 `Local\GaleDeck.PerformanceCenter.SingleInstance`，在启动真实后端或创建窗口前获取。未提升的真实启动先探测已有实例：若互斥量已存在（包括无法打开的高完整性实例）或旧版窗口仍在，则不发 UAC、不初始化后端，唤起现有 `GaleDeckNativeWindow`（隐藏的从托盘显示、最小化的还原）并显示原生提示；用户确认后第二进程正常退出。探测句柄在提权重启动前释放，避免父进程与提权子进程自相冲突；最终互斥量由实际 GUI 进程持有至退出，崩溃时由内核回收。已有 v0.6.1 或更早窗口但没有互斥量时也拒绝并存，防止升级期间两个版本争用硬件。互斥量访问被拒且无旧窗口时同样按已有实例处理；只有其他创建错误才报告启动失败。`--simulate` GUI 也受保护，CLI 控制命令不受影响。自动回归验证第二持有者被拒绝、首个 Guard 释放后可重新获取，以及提示包含已有实例与取消本次启动的说明；真实后端黑盒另验证最小化恢复、第二进程等待确认并退出 0、首实例持续运行以及正常退出后重新启动。
- 创建原生顶层窗口与消息循环，采用 Per-Monitor DPI Awareness V2，并处理 `WM_DPICHANGED`。布局使用逻辑 DIP，`Canvas::new_scaled` 在 `round(logical × DPI/96)` 的真实物理像素 PARGB 位图上绘制并用世界变换缩放，使 GDI+ ClearType 抗锯齿输出到原生像素而非放大低分辨率位图。实测 125% 缩放窗口/截图 1800×960，鼠标命中与窗口边框按同一比例换算。
- 每次重绘先在兼容位图上绘制整帧，再一次性复制到窗口，避免闪烁；仪表环、曲线、滑条、开关都是命中区域，由明确的 `Hit` 枚举驱动，不依赖隐藏控件树。
- **工程仪表视觉规范（v0.6）**：石墨中性表面 `#0E1114 / #181D22 / #20262D` 配冷中性文字；钢蓝 `#679FBE` 是唯一常规交互强调色，模式、开关、滑条与主按钮不再使用各自的霓虹色。暖琥珀仅用于待确认、高温预警等需要注意的状态，暗红仅用于错误、告警或删除。填充采用平面色；GDI+ 圆角上限为 8 DIP（胶囊形开关除外），去掉装饰性渐变、光晕、发光和巨大幽灵编号。保留图表内的轻量面积渐变与语义图标，正常遥测值用中性文字，达到预警阈值才着色。散热工坊的手动滑条与「应用手动转速」仅在当前确为手动模式时注册命中并启用；其他模式显示禁用态与操作提示，避免把草稿误认为生效。
- 支持鼠标移动、拖动、滚轮和键盘；滑条拖动实时发命令，但引擎在后台节流与校验。
- 六页：性能总览、散热工坊、场景中心、性能调校、诊断与日志、自动与预设。`--page` 取值 `home|cooling|scenarios|tuning|diagnostics|rules`，键盘 1–6 切换；总览五张场景卡（上三下二），场景中心五列卡片；`tuning` 左列 CPU、右列 GPU（状态、双滑条、应用 / 还原草稿、自动应用开关、实测证据）。`cooling` 顶部四控制来源为固件托管/智能闭环/手动定速/G 模式满转，图下显示当前智能档位原因与前馈；实时温度标签给 100% 节点徽标预留净空，避免重叠。`rules` 页用同一 GDI+ 画布实现四托管开关、防抖 chip、添加文本框、两列可翻页游戏名单和 × 移除、导出/导入预设、驻留与 CSV 开关。文本框只接收当前聚焦输入；文件选择由 `GetSaveFileNameW` / `GetOpenFileNameW` 原生对话框完成，取消不会发导出/导入命令，覆盖保存有系统确认。
- **托盘与退出**：`Shell_NotifyIconW` 注册 info 图标，处理 Explorer 重启的 `TaskbarCreated`、左键双击恢复、右键 `TrackPopupMenuEx`。菜单号与 `WM_COMMAND` 共用 `handle_tray_command`：1001 恢复并前台，1002 发 `Restore` 留在应用，1003 发 `QuitGracefully`。标题栏 X / `WM_CLOSE` 在非模拟且 `close_to_tray=true` 时 `ShowWindow(SW_HIDE)`，只隐藏，不停止 Agent 或桥；否则走退出。退出阶段禁重复入队，显示状态，等 `Event::Stopped` 再由主线程销毁窗口，超时作兜底。窗口销毁调用 `NIM_DELETE`、杀定时器、`PostQuitMessage`，保证不遗留托盘幽灵图标。模拟 / 截图不创建可见托盘副作用。
- `--screenshot PNG --exit-after-ms MS --demo-action NAME --demo-history N` 用于无人工操作生成文档截图与交互回归；`--demo-action` 也会驱动真实后端，因此真机测试要使用独立数据目录并注意会实际切换硬件。真实截获在保存后走正常退出以交还固件；`--demo-history` 只合成界面历史，不冒充真实测量。真实运行同样可以 `--page` 指定初始页；未模拟且 token 未提升时在创建窗口前用 `ShellExecuteW("runas")` 重新启动自己，保留 Unicode 参数，取消 UAC 只显示提示不写硬件。

## 7. 可靠性与已知边界

- v0.2.0 已完成真实硬件端到端验收：在提升的桌面会话中以 Medium 完整性标签的原生窗口 Release EXE 进行真实桥接、遥测、场景切换与多秒保活，抓到两路约 4700–4830 RPM。自动化环境若让编译产物继承低级标签，其子 PowerShell 同样降权，ACPI `InvokeMethod` 会被拒绝；应通过正常 UAC 或为测试副本设置合适的完整性标签。其他机器遇到 `Access denied` 时以管理员自检并检查安全软件/占用程序。
- **退出语义**：v0.3.0 起的默认标题栏关闭是隐藏窗口，**不是退出**，Agent、桥、G 保活与智能闭环继续运行。托盘「交还固件并退出」或关闭驻留策略后的正常退出走 `QuitGracefully`，恢复基线并 `Stopped`，Rust Drop 回收桥；真机实测退出后无进程、基线文件清空，随后固件接管。超时 3 秒兜底、`TerminateProcess`、任务管理器强杀、断电或挂起无法保证恢复，可能保留最后档位或 GPU 偏移，需要重启 GaleDeck 后显式恢复。CLI 短生命周期同样没有持续保活或闭环，G 的真实 100% 直驱、智能模式持续采样与负载后自动回撤需要 GUI 进程运行；CLI `scenario smart` 只完成当下进入与首档应用。
- ACPI 方法命名空间由厂商固件定义，其他型号可能编码不同；修改适配时优先扩展 `WmiAwcc::connect/probe` 与配置化编码，保持默认固件托管。
- CPU 使用率来自系统性能计数器，GPU 指标来自 `nvidia-smi` 采样；它们可能与任务管理器瞬时口径略有差异。
- GPU 调频依赖设备与驱动支持 NVML 接口；可用范围因型号/驱动而异，GaleDeck 只开放保守范围。写成功以驱动回读为准，动态调频仍受功耗、温度与驱动策略影响；短时单机基准不是所有游戏的帧率保证。GPU 偏移失败不阻断散热控制，但强制终止进程或驱动重置后可能保留最后偏移，需显式 `gpu off` / `rollback` 还原。
- 不实现 EC 寄存器直写、内核驱动、GPU 电压/功耗墙/频率锁定、私有超频或绕过 Windows 电源权限。温度保护与 RPM 核验都依赖 GaleDeck 正常运行、固件可响应；系统挂起、进程被强制终止、固件本身失灵或安全软件阻断不属于可保证范围。RPM 核验是反馈阈值检查，不承诺所有负载/固件/样本都达到额定上限。
