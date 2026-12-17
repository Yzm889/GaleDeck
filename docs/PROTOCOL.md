# GaleDeck 技术说明：AWCC 桥接、控制编码与状态机

这份文档记录实现所依赖的接口、协议边界和关键设计取舍，方便其他游匣型号适配与审阅。

## 1. 为什么需要一层很小的托管桥接

戴尔 G 系列的 AWCC 热接口由 ACPI-WMI 提供程序 `AWCCWmiMethodFunction` 暴露，实例通常为：

```text
AWCCWmiMethodFunction.InstanceName="ACPI\PNP0C14\AWCC_0"
```

在 G15 5520 上，Rust 侧用 `windows` crate 打开 `root\wmi`、找到实例、准备输入参数均正常，但调用 `ExecMethod` / `Thermal_Information` 返回 `0x80041003`（Access denied）。同一时刻，.NET `System.Management.ManagementObject.InvokeMethod` 正常。查阅 .NET 的 `ManagementObject` 实现可见它通过受保护的 `WmiNetUtilsHelper` / `IWbemServices` 路径调用方法，而非普通应用侧 COM 代理。

因此 GaleDeck 采用混合边界：

- **Rust 原生**：UI、状态机、Windows Power API、性能计数器、nvidia-smi、文件与遥测。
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

`ScenarioId::awcc_profile` 会把不支持的普通档位回退到均衡，但 `GMode` 返回 `Some(0x00)`：这是 GaleDeck G 极速的有效运行时策略，不是固件枚举出来的 G Mode。`caps.gmode_profile` 仍可记录探测到的 `0xAB`，仅作能力元数据，不再作为 v0.2.0 的 G 极速写入值。G 系列识别不依赖写探测：读取 `HKLM\HARDWARE\DESCRIPTION\System\BIOS` 的 `SystemProductName` / `SystemFamily`，后者规范化为纯大写字母数字，所以 `GSeries`、`G Series`、`G-Series` 均可识别。

### 3.4 G 极速：为什么是 Custom 0x00 + 双 100% 保活

在 G15 5520 上只激活 `0xAB` 并不等于双扇满转：轻载历史与复测均在约 1500–2200 RPM，固件 boost 还会自行下降。仅写一次 100%（甚至写 255）后 boost 很快衰减，RPM 只有短时上冲。即使在 `0xAB` 下每约 0.8 秒重写双 100%，也观察到一路高、一路跌至约 1500 RPM，CPU boost 被固件下调，不能可靠维持对称满转。

最终采用的已验证路径：

1. `Thermal_Control(0x0001)` 激活 Custom `0x00`；
2. 对每路风扇计算 `(fan_id, 100)`，逐路发送 `Thermal_Control((fan_id << 8) | (100 << 16) | 0x02)`；
3. Agent 在 `FanMode::Extreme` 时每约 **320 ms** 重试/重写双路 100%，不做普通 1200 ms 节流，也不因 `targets == last_applied` 跳过；若读到 profile 被改走则先取回 `0x00`；
4. 每次写入错误记日志并回退固件；`Owned/active_scenario` 只由实际状态机设置，UI 展示 `G 狂暴满转`、目标 `100%/100%` 与实测 RPM。

真实固件与原生窗口 Release EXE 长跑抓取到双目标 100%、CPU 4761 / GPU 系统 4807 RPM；复测 4830 / 4761 RPM，接近额定 4800。保活停止后转速因惯性短时保持，boost 与目标最终回落；新启动的 UI 进程会显示「固件托管」而非伪称仍由 GaleDeck 接管。该策略已验证于本机，其他型号的 EC 响应仍以实测为准。

## 4. Windows 处理器电源策略

原生调用 `PowerGetActiveScheme`、`PowerRead/Write{AC,DC}ValueIndex`，最后 `PowerSetActiveScheme` 刷新。修改三个 `SUB_PROCESSOR` 设置：

```text
PERFBOOSTMODE    be337238-0d82-4146-a960-4f3749d470c7  睿频档
PERFEPP          36687f9e-e3a5-4dbf-b1dc-15eb381c6863  能效偏好
PROCTHROTTLEMAX  bc5038f7-23e0-4960-96da-33abaf5935ec  最大频率上限
```

Rust 侧 `PowerSettings::clamped` 幂等收敛范围，`rollback.ini` 只保存 GaleDeck 会写的字段。场景选择器同时决定 AC 与 DC 两组值，`power_link` 关闭时切换热场景不会覆盖手动调校的电源草稿。

## 5. 工作线程与安全状态机

```text
Command::{Tick, SetScenario, SetFanMode, SetManualFans, SetCurve,
          SetAuto, SetPowerLink, ApplyPower, SetTelemetry, Refresh,
          Restore, ExportCsv, Barrier, Shutdown}
Event::{Snapshot, Log, Fatal, Barrier}
```

- GUI 只负责绘制与发命令；模拟和真实模式共用同一引擎和 `Backend` trait。
- 启动时探测能力与采样，不把「可调用 `Thermal_Information`」误当成「可写任意风扇」。
- 首次真实写操作前 `ensure_rollback` 保存原 profile、各风扇 boost（若可读）和电源设置，落盘成功后才继续。
- 场景切换顺序：保存基线 → 写热策略 → 写电源；部分失败时记录实际状态并允许回滚，UI 以最新遥测为准而非乐观显示。
- 曲线/手动模式：
  - 每次采样后根据热区计算目标；
  - 任一热区 `>= 92°C` 则全部风扇目标 100%，无需等待常规冷却时间；
  - 常规目标周期写入间隔至少 1200 ms，目标未变化不重复写；
  - 连续两次无有效温度 → 交还固件；
  - 写入错误 → 交还固件；
    - 外部程序改走 profile → 尝试恢复 Custom 并记日志。
    - 每次实时手动调整是显式用户动作，可以直接写目标；批量命令（如 GUI 拖动结束）在工作线程串行合并执行。
- G 极速（`FanMode::Extreme`）：每约 320 ms 保活两路 100%，无视普通节流与相同目标跳过；切换均衡停止直驱并交还固件。回归测试 `g_extreme_reapplies_full_fans_and_recovers_drift` 覆盖持续重写、夺回漂移 profile 与切回均衡。
- 自动托管仅当总开关 `auto_enabled=true`：
  1. 电池供电且 `auto_battery` → 续航；
  2. 接通电源、`auto_game` 且前台进程名命中 `game_processes` → G 极速；
  3. 否则维持当前场景，不凭空切换。
  规则键变化才触发动作，避免每秒重复写 EC。`auto_enabled` 默认关闭。
- 遥测历史固定上限 7200 点；采样默认 1000 ms，可在 `config.ini` 调整。遥测记录失败不会阻塞硬件控制。
- `Barrier` 使 CLI 的批量命令有确定完成顺序，例如 CLI 单独进程执行动作后读取快照再退出。

## 6. 界面实现

纯 Win32 + GDI+，无 WebView：

- 默认编译为 Windows GUI 子系统，启动不分配可见控制台；非模拟且未提升时用 `ShellExecuteW("runas")` 提权并保留 Unicode 参数，UAC 取消则给出原生错误提示。CLI 以 `--no-default-features` 从同一源编译。
- 创建原生顶层窗口与消息循环，采用 Per-Monitor DPI Awareness V2，并处理 `WM_DPICHANGED`。布局使用逻辑 DIP，`Canvas::new_scaled` 在 `round(logical × DPI/96)` 的真实物理像素 PARGB 位图上绘制并用世界变换缩放，使 GDI+ ClearType 抗锯齿输出到原生像素而非放大低分辨率位图。实测 125% 缩放窗口/截图 1800×960，鼠标命中与窗口边框按同一比例换算。
- 每次重绘先在兼容位图上绘制整帧，再一次性复制到窗口，避免闪烁；仪表环、曲线、滑条、开关都是命中区域，由明确的 `Hit` 枚举驱动，不依赖隐藏控件树。
- 支持鼠标移动、拖动、滚轮和键盘；滑条拖动实时发命令，但引擎在后台节流与校验。
- `--screenshot PNG --exit-after-ms MS --demo-action NAME --demo-history N` 用于无人工操作生成文档截图与交互回归；`--demo-action` 也会驱动真实后端，因此真机测试要使用独立数据目录并注意它会实际切换硬件。真实运行同样可以 `--page` 指定初始页。

## 7. 可靠性与已知边界

- v0.2.0 已完成真实硬件端到端验收：在提升的桌面会话中以 Medium 完整性标签的原生窗口 Release EXE 进行真实桥接、遥测、场景切换与多秒保活，抓到两路约 4700–4830 RPM。自动化环境若让编译产物继承低级标签，其子 PowerShell 同样降权，ACPI `InvokeMethod` 会被拒绝；应通过正常 UAC 或为测试副本设置合适的完整性标签。其他机器遇到 `Access denied` 时以管理员自检并检查安全软件/占用程序。
- 跨进程/退出恢复：关闭 GUI 即停止轮询、自动规则与 Extreme 保活，桥接子进程由 Rust `Drop` 回收；硬件不会自动重置为出厂值，惯性转速衰减由固件完成，原始基线需显式 `rollback`。CLI 短生命周期同样没有持续保活。
- ACPI 方法命名空间由厂商固件定义，其他型号可能编码不同；修改适配时优先扩展 `WmiAwcc::connect/probe` 与配置化编码，保持默认固件托管。
- CPU 使用率来自系统性能计数器，GPU 指标来自 `nvidia-smi` 采样；它们可能与任务管理器瞬时口径略有差异。
- 不实现 EC 寄存器直写、内核驱动、电压/功耗墙破解，也不绕过 Windows 电源权限。温度保护逻辑的失效安全只保证在 GaleDeck 正常运行且固件可响应时有效；系统挂起、进程被强制终止或固件本身失灵不属于可保证范围。
