# GaleDeck · 游匣性能中枢

[简体中文](README.md) | [English](README_EN.md)

面向 **戴尔游匣 G 系列** 笔记本的开源原生性能控制软件。GaleDeck 把固件热策略、双风扇控制、Windows 处理器电源策略和 **NVIDIA 驱动级 GPU 频率加速**放进同一个中文界面，并提供反馈核验、自动场景、托盘常驻、预设与回滚。

> **v0.8.1 · 修复主题切换点击并升级现代圆角界面**：无边框窗口曾把标题栏主题按钮区域判为窗口拖动区，吞掉点击事件；现在已绘制交互区域优先按客户区处理，冷钢蓝 / 赤焰蓝 / 熔橙蓝三套主题可正常点击循环并持久化。同时解除 GDI+ 圆角被截断为 8 px 的限制：卡片统一 16 px 圆角，面板内嵌容器、输入框、按钮、导航项与顶部胶囊控件同步圆角，Windows 11 外框使用 DWM 圆角。
>
> **v0.8.0 · 统一热控策略引擎、自动/手动锁定与主题动效**：新增可选「自动」模式，按电源、负载、温度与前台游戏在静音 / 均衡 / 性能（G）之间决策，带防抖与滞回；完整手动选择始终保留，点击任意手动模式会立即锁定，自动策略不会抢回。标题栏可切换冷钢蓝 / 赤焰蓝 / 熔橙蓝三套主题并持久化；主页 CPU / GPU 风扇按实测 RPM 旋转，低开销且尊重减弱动效设置。缺失 AWCC 固件接口时可降级启动，其他控制路径继续可用。
>
> 自动模式不是固定写死一个档位：它把温度与负载作为决策输入，插电游戏或持续高负载自动进入性能档，离电或低载回到安静 / 均衡；**手动优先，自动永不覆盖你的显式选择。** 旧的 `smart` 配置键与命令继续作为自动模式兼容入口。

![GaleDeck v0.8.1 性能总览](docs/screenshots/v081-home-red.png)

*上图由模拟后端生成，展示 v0.8.1 赤焰蓝主题、现代圆角五模式总览与双风扇状态；界面明确标注“模拟遥测 / 模拟后端”。真实硬件数据与实测见下文；真机实拍见 [实时智能调校截图](docs/screenshots/live-smart-high.png)。*

原生 Rust + Win32 + GDI+，窗口程序约 **0.95 MB**。无 Electron、WebView2、.NET 桌面框架、内核驱动或 GaleDeck 系统服务。源码以 GPL-3.0-or-later 发布，Rust 侧仅依赖 `windows 0.62.2`；GPU 调频由系统 NVIDIA 驱动提供的 `nvml.dll` 完成，不附带厂商二进制。

## 五种模式

| 模式 | 风扇与热策略 | CPU 电源策略 | GPU 驱动偏移 | 适合 |
| --- | --- | --- | --- | --- |
| **静音** `quiet` | 固件 Quiet `0xA3`；不支持时回退均衡 | AC 睿频关闭 / EPP 55 / 上限 82%；DC 关闭 / EPP 75 / 上限 72% | 不应用 | 办公、影音、需要低噪声 |
| **均衡** `balanced` | 固件 Balanced `0xA0` 或固件回报的均衡 ID | AC 睿频标准 / EPP 25 / 上限 100%；DC 标准 / EPP 50 / 上限 100% | 不应用 | 日常插电或电池使用 |
| **性能（G）** `gmode` | Custom `0x00`，双风扇目标 100%，约每 320 ms 重写保活，核验双扇提速反馈 | AC 睿频极速 / EPP 0 / 上限 100%；DC 标准 / EPP 25 / 上限 100% | 自动 GPU 调频开启时应用已保存偏移，默认 +120 / +300 MHz | 游戏、渲染、压测，接受噪声换散热与性能 |
| **自动** `smart` | 按策略在静音 / 均衡 / 性能（G）之间选择并执行对应热策略；带防抖、滞回与高温保护 | 随自动决策切换 | 仅当自动选择性能档且自动 GPU 调频开启时应用；离开后还原 | 希望日常安静、负载来了自动加码 |
| **手动** `manual` | Custom `0x00`；CPU、GPU 两路风扇分别设 30–100% 定速 | 日常档；不主动超频 | 不应用，进入时还原 G / 自动留下的偏移 | 固定负载、自定义风量、诊断对照 |

- 固件 `0xAB` 仅作为探测能力元数据保留，不是 GaleDeck G 的写入目标。
- 自动托管总开关默认关闭。点击「自动」卡片启用策略后，顶栏会显示当前自动执行档位，对应卡片标注“自动选用”；点击任意其他场景、手动定速或调整手动风扇都会立即关闭自动并锁定手动选择。规则只在 GaleDeck Agent 运行时生效，没有安装服务。
- 手动模式与自动模式中的手动风扇设定是不同入口：先在散热工坊顶部选择「手动定速」，右侧两路滑条和应用按钮才会启用；未选择时滑条与按钮明确置灰，避免把草稿误认为已生效。
- 「恢复接管前状态」与 CLI `rollback` 按首次接管前的基线恢复热策略、风扇 boost、CPU 策略和 GPU 偏移。G 与自动模式共用同一份回滚基线，不重复覆盖。

### 自动模式到底智能在哪里

1. **按上下文选择已有档位，而不是暗中改参数**。自动策略读取前台游戏、AC / DC 供电、负载与温度，在静音、均衡、性能（G）三个明确档位之间选择并套用其完整配置；每次决策都会在日志写明原因。
2. **插电游戏与持续高负载优先性能**。前台游戏且接通电源，或插电高负载且温度有空间时选择性能（G）；离电低载低温时回到安静；其余场景使用均衡。负载、电源或温度越界时自动回到更保守档位，92°C 作为安全回撤参考。
3. **防抖与滞回**。自动切换沿用 `auto_delay_ms` 防抖延迟，避免短时进程、温度波动或瞬间负载导致来回抖动；失败的硬件写入只记录一次告警，不伪报生效。
4. **手动选择是最高优先级**。点击静音、均衡、性能（G）、手动场景或任意手动风扇入口都会立即关闭自动模式并锁定；自动策略永不抢回。手动场景的“手动”与 `Custom` 意图同样不会被自动选中。
5. **仍保留真实反馈与回滚**。自动选择某档位后，实际写入仍走与手动模式相同的回读核验、告警与回滚路径；离开性能档或退出程序时还原 GPU 偏移和接管前基线。

## 功能地图

### 01 性能总览

- 当前实际场景、CPU / GPU 温度、实时风扇转速、处理器负载、独显功耗与供电状态一屏总览；趋势图支持温度、转速、负载。
- 五张场景卡：静音、均衡、性能（G）、自动、手动；只在 GaleDeck 确实接管时高亮。固件自发处于 Custom `0x00` 时显示中性的「固件自管」，不把裸 Custom 误报成 G。
- 自动模式显示当前执行档位与原因，对应卡片标注“自动选用”；顶栏一键循环冷钢蓝 / 赤焰蓝 / 熔橙蓝三套主题并持久化。主页 CPU / GPU 风扇图标按实测 RPM 旋转，转速越高越快；100 RPM 以下静止，5000 RPM 饱和，并尊重 `GALEDECK_REDUCED_MOTION` 与系统减弱动效设置。
- 趋势图支持温度、转速、负载；G 模式的底部状态与散热页同步显示双扇反馈核验状态。

### 02 散热工坊

- 顶部四种控制来源：**固件托管**、**智能闭环**、**手动定速**、**G 模式满转**。
- 智能闭环展示六节点温度曲线、负载前馈、实时目标与高性能档状态；保留静音 / 正常 / 强冷三套曲线预设。旧的 `curve` 配置键与 `fan curve` 命令兼容读取为智能闭环。
- 手动定速独立控制双路 30–100%，仅在该模式下启用右侧调节与「应用手动转速」。G 使用 Custom `0x00` + 双路 100% 约每 320 ms 周期直驱；反馈核验使用固件 RPM 上限与接管前基线，写入目标不冒充实测转速。

![散热工坊：智能闭环与实时反馈](docs/screenshots/cooling.png)

*智能模式下，手动定速区域明确置灰并提示先选择顶部模式。切到手动模式后，两路滑条、数值与「应用手动转速」启用：*

![散热工坊：手动模式启用双路定速](docs/screenshots/manual-active.png)

### 03 场景中心

- 五个场景同屏对比，每张卡显示适用情境、实际热策略与关键设定；详情卡说明 CPU、GPU 与风扇的协同。
- 选择 G 或智能模式的高性能档时会同时应用已保存的 GPU 偏移；选择静音、正常、手动或智能模式回撤时会还原基线。

![场景中心：五模式](docs/screenshots/scenarios.png)

### 04 性能调校：CPU + GPU

- 左列保留 Windows 活动电源方案的睿频模式、能效偏好 EPP、最大频率上限，AC / DC 独立草稿后应用；不新建电源方案。
- 右列是 **GPU 频率加速**：显示驱动支持状态、当前核心 / 显存偏移、G / 智能模式自动应用开关、两条独立滑条、应用与还原按钮，以及本机实测证据。
- GPU 默认偏移核心 **+120 MHz**、显存 **+300 MHz**，`G 自动应用` 默认开启，同样用于智能模式高性能档。可单独关闭自动应用并立即恢复 GPU 基线，风扇控制不受影响；之后手动「应用 GPU 调频」仍可独立使用。
- 每次应用先读驱动当前值，设置后逐项回读，必须与请求完全一致；写显存失败会回滚已写的核心偏移并报告错误。驱动不可用时 CPU 与散热控制继续工作。

![性能调校：CPU 与 GPU](docs/screenshots/tuning.png)

### 05 诊断与日志

- 展示型号、BIOS、管理员权限、热策略 / 电源 API、风扇与关联传感器、实时温度、运行日志与告警；CLI `doctor` 还报告 NVIDIA 驱动调频可读写状态与当前偏移。

![诊断与日志](docs/screenshots/diagnostics.png)

### 06 自动与预设

- 四个托管开关；自动切换要求上下文连续稳定默认 3 秒（可选 1 / 2 / 3 / 5 / 10 秒），到期只执行一次；当前上下文内手动选择优先，不被自动规则抢回。
- 游戏名单按前台 `.exe` 名匹配，忽略大小写、只取 basename、限制 120 字符；添加的文本仅作名单数据，不启动、不注入游戏进程。
- 标题栏关闭默认隐藏到托盘，采样、CSV、自动规则、风扇闭环、G 保活与 GPU 偏移继续运行。关闭驻留后 X 或托盘「交还固件并退出」走优雅退出，恢复接管前基线。
- 同一 Windows 会话内只允许一个 GaleDeck GUI 实例。已有实例运行时再次打开，会先还原最小化或托盘中的现有窗口，再弹出原生提示说明本次启动已取消；重复启动的进程不初始化后端、不写配置或硬件，点击「确定」后退出。CLI 是短生命周期控制客户端，仍可与 GUI 同时运行。
- 导出 `.galedeck.ini` 明文预设，含风扇、智能曲线、手动值、电源草稿、GPU 开关与偏移、自动、防抖、名单和窗口偏好；不含机器身份、遥测历史或回滚快照。导入先校验版本、关键键与六节点曲线，再应用并保存。v0.3 旧预设缺少 GPU 字段时按关闭导入，避免无意开启超频。

![自动与预设](docs/screenshots/rules.png)

## 真实硬件验收

测试机 **Dell G15 5520，i7-12700H + RTX 3060 Laptop，Windows 11 26100，NVIDIA 驱动 621.47，BIOS 1.44.0**。以下为真实后端采集，不是界面模拟。

### v0.7.0：启动诊断与异常恢复

- 交互式启动失败时记录版本、EXE 路径、工作目录与错误文本到 `%LOCALAPPDATA%\GaleDeck\logs\startup.log`；弹窗改为「重试 / 取消」，重试在当前进程内重新执行完整启动流程（后端初始化、单实例检查与窗口创建）。
- PowerShell AWCC 桥接的 stderr 不再丢弃：每次连接前追加时间戳标记，脚本初始化或 CLR 报错会进入同目录的 `awcc-bridge-stderr.log`，与原有 6 次退避重试配合定位 `Access denied`。
- 非模拟、非截图模式的 GUI 启动若检测到可解析的 `rollback.ini`，弹出原生确认框说明上次接管可能尚未交还；选择「是」立即向 Worker 发送 `Restore`，选择「否」保持现状并稍后手动恢复。
- Release 构建与单元测试覆盖上述启动参数判定、错误文案、日志追加、日志目录创建与恢复提示开关；完整统计见下文「构建与测试」。

### v0.6.2：单实例保护与重复启动提示

- Release GUI 在真实后端、真实遥测下启动后最小化；再次启动同一 EXE，原实例从最小化恢复，第二个进程进入等待状态并显示标题为「GaleDeck · 已有实例在运行」的系统提示。窗口文字核对为「GaleDeck 已经在运行，无需重复启动。」并说明本次启动已取消，避免多个实例同时控制风扇与显卡。
- 点击「确定」后第二进程以退出码 0 结束，第一实例继续采样且仍为唯一 GUI；对第一实例执行正常退出后，第三次启动成功并正常结束，证明互斥量随进程生命周期正确释放，不存在崩溃或退出后的残留占用。
- 自动化回归包含两项新增测试：命名互斥量拒绝第二个持有者并在释放后可重新获取；提示文案明确告知已有实例及本次启动已取消。Release 共 **22 passed / 0 failed**。

![v0.6.2 真机：第二次启动的原生提示](docs/screenshots/single-instance-notice.png)

### v0.6.1：应用图标与托盘

- 多尺寸 `RT_GROUP_ICON` 随二进制发布，Explorer、窗口标题栏、任务栏与通知区域使用同一设计，不依赖外部图标文件或安装器。
- 托盘图标使用嵌入的 16/20/24/32 px 资源，按当前系统小图标尺寸加载；退出时释放图标句柄。首次注册失败会每 500 ms 重试，Explorer 重启后由 `TaskbarCreated` 触发重新注册。
- 真机验证覆盖应用内嵌图标、窗口与任务栏外观、托盘右键菜单，以及隐藏到托盘后继续采样、恢复窗口、正常退出并交还固件。

### v0.6.0：新界面真机回归

- 原生 Release GUI 在真实后端完成 G 模式会话，截图显示型号 Dell G 系列、BIOS 1.44.0、真实温度与负载；`GALE 0.6.0`、G 模式选中状态与「当前使用」位于卡片右上，不再与底部说明重叠。CPU 温度 85°C 时数值与仪表环转为琥珀预警色，其他正常遥测值保持中性。
- 同一会话独立 NVML 探针在运行中读到核心 **+120 MHz**、显存 **+300 MHz**；截图退出后探针回读 **0 / 0**，回滚文件清空、无残留进程。改版未改变 v0.5 已验证的五模式控制、智能闭环与安全回撤逻辑。

![v0.6.0 真机：工程仪表风格的 G 模式总览](docs/screenshots/live-v060-gmode.png)

### v0.5.0：智能模式自动调校与回撤

- **纯 GPU CUDA 负载，GUI 实际运行**：启动后先用独立 NVML 探针与 `nvidia-smi` 连续采样，4.5 秒后启动 22 秒 CUDA 整数基准。最初偏移为 0 / 0；约 5.3 秒探针开始持续读到核心 **+120 MHz**、显存 **+300 MHz**，同时 GPU 频率约 2,017–2,032 MHz、显存报告 7,151 MHz、利用率 97–98%、功耗约 115–121 W、GPU 温度约 68–70°C。GUI 截图显示「智能模式 / 高性能档 / 固件热策略 0x00 · 智能闭环 · 高性能档」与真实温度、负载、功耗。
- 该轮 CUDA 基准完成 **858.73 × 10⁹ 线程迭代 / 秒**（另一轮 860.48 × 10⁹），说明智能模式提升后实际执行了同一计算负载；这不是与原始偏移同轮的严格 A/B，不能把差值全部归因于偏移。受控的原始 / 超频对照见下方 v0.4.0 基准。
- 负载中 CPU 温度约 62–64°C、GPU 温度约 68–70°C，因此没有触发 88°C 回撤；风扇目标约 **88–89%**，实测 RPM 约 **4,470–4,626**。相比 G 的固定 100% 目标，智能模式选择较低风量同时保持性能档，这是负载前馈 + 曲线下限 + 热余量共同决定的，不是额定满转。
- **负载结束自动回撤**：另一轮运行 22 秒 GPU 负载后 GUI 继续运行；探针在负载结束后约 3 秒读到偏移回到 **0 / 0**，无需退出程序。遥测中目标占空比从 89% 开始缓降，实测转速因机械惯性下降更慢。程序退出后再次独立回读仍为 0 / 0，无遗留超频。
- **高温回撤保护**：CPU 20 线程 + GPU CUDA 同时压测时，CPU 温度一度达到 88–90°C；智能模式退出高性能档、GPU 偏移回到 0 / 0，但前馈使风扇目标继续到 90%，实测约 **4,728 / 4,773 RPM**。界面显示日常档而非高性能档，证明高温优先于性能。另一轮截图位于 `docs/screenshots/live-smart-daily.png`。
- **驱动安全**：+120 / +300 的读写与回滚在 v0.4.0 已通过独立 NVML 探针验证；v0.5.0 真机采样记录在 `docs/screenshots/live-smart-high.png` 对应会话。关闭自动 GPU 调频、手动还原、离开 G / 智能高性能档、托盘正常退出均走回读确认与还原路径；强制结束进程、蓝屏、断电或系统挂起不能执行恢复，重启后可用 `rollback` / `gpu off`。

![v0.5.0 真机：智能模式在 CUDA 负载下进入高性能档](docs/screenshots/live-smart-high.png)

*真实硬件截图：纯 GPU CUDA 负载中，CPU 约 63°C、GPU 约 68°C，独显功耗约 119 W；界面显示智能模式高性能档，独立探针持续读到核心 +120 MHz / 显存 +300 MHz。*

### v0.4.0：GPU 驱动调频与受控吞吐收益

- 旧 NVAPI 私有写方法返回 `NVAPI_NOT_SUPPORTED`，最终采用 `nvml.dll` 的 `nvmlDeviceGetClockOffsets` / `nvmlDeviceSetClockOffsets`，设置后逐项读取确认。GUI 与 CLI 都能应用并还原；跨进程仍能找回首次记录的原始基线。
- 独立 CUDA Driver API 整数基准，sm_86，180×256 线程，每线程 50,000 次迭代，运行 12 秒；两组均处于 P0、GPU 利用率约 99%，期间无其他重负载。

| 指标 | 原始偏移 0 / 0 | 核心 +120 / 显存 +300 MHz | 变化 |
| --- | ---: | ---: | ---: |
| 完成线程迭代吞吐 | 740.35 × 10⁹ 次/秒 | 894.98 × 10⁹ 次/秒 | **+20.9%** |
| 平均图形时钟 | 1,915.65 MHz | 2,047.36 MHz | +6.9% |
| 平均显存时钟报告值 | 7,001 MHz | 7,151 MHz | +150 MHz |
| 平均 GPU 功耗 | 114.70 W | 121.14 W | +6.44 W |
| 平均 GPU 温度 | 67.4°C | 64.5°C | 两次短测有差异，不据此承诺超频更凉 |

- 这是**固定工作负载、短时、单台机器**的结果，证明驱动偏移真实生效并能改善该计算负载的吞吐；不代表所有游戏帧率、所有显卡或长时间稳定性都按同比例提高。核心 / 显存体质、功耗墙、温度墙与驱动版本都会影响实际频率。
- 本机驱动报告可编辑范围更宽；GaleDeck 为界面与自动策略采用较保守范围：**核心 −100…+200 MHz，显存 −200…+600 MHz**。驱动接受并回读一致是应用成功的依据，不保证芯片始终锁定在该频率。
- 软件不写 GPU 电压、不提高功耗墙、不锁定频率、不修改 vBIOS；CPU 电源策略只调整 Windows 已公开的睿频模式、EPP 与最大频率上限。纯 CPU 重载实测中 Windows 默认调度已能自动维持高频，因此不把 CPU 设置宣传为大幅吞吐增益。

![v0.4.0 真机：G 模式已应用 GPU 偏移并回读](docs/screenshots/live-tuning-gmode.png)

### v0.3.0 保留：风扇直驱、反馈核验与托盘

![真机 G 模式的反馈核验](docs/screenshots/live-gmode.png)

- 真实后端 G 模式：Custom `0x00`，双路目标 100%，该次截图 CPU 风扇 **4,228 RPM**、GPU / 系统风扇 **3,973 RPM**，显示「G 100%直驱 · 双扇提速已核验」。更长运行与高负载对照曾记录 4,500–4,830 RPM，不保证每个样本恰好等于额定 4800。
- 反馈阈值随固件上限与接管前基线计算：基线未接近上限时预期 `max(80% 上限, 基线 + 300 RPM)`；基线已超过上限 90% 时只要求不明显回落。约 8 秒后单边不足会显示实测峰值与告警。
- 真机托盘：`WM_CLOSE` 隐藏后进程、桥、CSV 与 duty 100/100 继续；恢复显示后数据延续；托盘退出共用路径后数秒内干净退出，固件重新托管、转速按惯性衰减。
- 自绘窗口 Per-Monitor V2，125% 缩放下文档图输出原生 1800×960；隐藏 PowerShell 无可见窗口。

## 快速开始

1. 从 [Releases](https://github.com/Yzm889/GaleDeck/releases/latest) 下载 v0.8.1 独立版 `GaleDeck.exe`（约 0.95 MB），放到任意普通可写目录；无需安装或附带文件。发布页同时提供完整 win64 包与源码压缩包。
2. 直接双击 `GaleDeck.exe`，需要硬件写入时请求原生 UAC。只体验界面可运行 `GaleDeck.exe --simulate`，不请求提权也不写硬件。
3. 发行 GUI 为 Windows 图形子系统，AWCC 桥接脚本编译进 EXE，通过系统 Windows PowerShell 5.1 的 `System.Management` 在内存中隐藏运行；无需可见控制台、Python 或 .NET SDK。
4. 首次先看「诊断与日志」。静音 / 正常用于验证固件档位；G 会同时应用激进 CPU 策略、双风扇 100% 与 GPU 偏移；智能模式从日常档起步，在高负载且热余量足够时自动升级。建议先关闭其他厂商超频 / 调优模块，避免互相覆盖。
5. 结束保活与调频：托盘右键「交还固件并退出」，等待恢复基线并退出。X 默认只是隐藏到托盘；在「自动与预设」关闭驻留后 X 才直接退出。

完整 ZIP 另含同源的 `galedeck-cli.exe`。单独发布的 `GaleDeck.exe` 是图形程序，不向终端打印 CLI 输出。

## 命令行客户端

发行包 `galedeck-cli.exe`；`--simulate` 不碰硬件。**子命令在前，通用选项在后**。

```text
galedeck-cli status [--json] [--simulate] [--data-dir DIR]
galedeck-cli doctor [--simulate] [--data-dir DIR]
galedeck-cli scenario <quiet|balanced|gmode|smart|manual> [--simulate]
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
.\galedeck-cli.exe scenario smart --simulate
.\galedeck-cli.exe scenario manual --simulate
.\galedeck-cli.exe gpu set 120 300 --simulate
.\galedeck-cli.exe gpu off --simulate

# 真机（UAC 提升的终端，会真实改写调校）
.\galedeck-cli.exe gpu show
.\galedeck-cli.exe gpu set 120 300
.\galedeck-cli.exe gpu off
.\galedeck-cli.exe rollback
```

CLI 是短生命周期控制 / 诊断客户端：`scenario smart` 会立即进入智能闭环并应用日常档，但进程退出后不再有后台控制器持续采样与调速；持续智能闭环、自动切换、托盘保活请让 GUI 保持运行。`scenario gmode` 会写热策略与 CPU 策略，并按已保存的 GPU 设置应用偏移；`gpu set` 会立即写入 NVIDIA 驱动并保存偏好。**GPU 偏移由驱动保持，不会因 CLI 进程退出自动消失**；需要还原时运行 `gpu off`、`rollback`，或者让 GUI 优雅退出。旧 `saver` 输入作为智能模式兼容别名，`fan curve` 兼容为智能闭环。

## 数据与恢复

默认目录 `%LOCALAPPDATA%\GaleDeck`，`--data-dir DIR` 可重定向。

| 路径 | 内容 |
| --- | --- |
| `config.ini` | v5 配置：托管、防抖、名单、托盘、遥测、风扇模式、智能曲线、手动值、CPU 电源草稿、GPU 开关与偏移、轮询周期 |
| `rollback.ini` | 首次改写前捕获的 profile、各扇 boost、CPU 策略与 GPU 原始偏移；成功恢复后清除 |
| `telemetry\telemetry-YYYY-MM-DD.csv` | 按日追加的实时遥测；关闭记录开关可停 |
| `exports\galedeck-cli-*.csv` | `export` 导出；GUI 本次会话 CSV 走保存对话框 |
| `logs\startup.log` | GUI 启动失败诊断：时间、版本、EXE 路径、工作目录与错误文本，按次追加 |
| `logs\awcc-bridge-stderr.log` | PowerShell AWCC 桥接的 stderr 与每次连接尝试标记，用于排查初始化失败 |

- 旧 v4 配置可读；`fan_mode=curve` 与 `curve_name=均衡` 自动按智能闭环 / 正常曲线理解，保存后写回新名称。恢复的是 GaleDeck 首次接管前的基线，不是出厂重置。
- **X 隐藏**时 Agent、保活、智能闭环与 GPU 偏移都继续；**托盘退出**会排队 `QuitGracefully`，恢复基线、报告 `Stopped` 后销毁窗口，3 秒兜底。
- 强制结束、断电、蓝屏或系统挂起不能自动执行恢复；硬件或驱动可能保留最后值。下次以交互方式启动 GUI 且仍存在有效 `rollback.ini` 时，会弹出「发现未恢复的硬件状态」提示：选「是」立即交还热策略、风扇、CPU 电源与 GPU 偏移基线，选「否」保留现状。也可在任何时候用 `rollback` / 界面「恢复接管前状态」，或 `galedeck-cli.exe gpu off` 只交还 GPU 原始偏移。退出后的高转速可能只是机械惯性。

## 构建与测试

Windows 10/11 x64、Rust 1.82+、MSVC Build Tools；验证环境 Rust 1.100.1，可用 Cargo 缓存离线构建。运行时 GPU 功能需支持相应 NVML 入口的 NVIDIA 驱动；其他设备上显示不可用。

```powershell
cargo fmt --check
cargo test --release --offline --no-default-features   # CLI 特性测试
cargo test --release --offline                         # 默认 GUI 特性，含启动与恢复提示测试
cargo build --release --offline                        # 默认 GUI，windows 子系统
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck.exe -Force
cargo build --release --offline --no-default-features  # 控制台 CLI
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck-cli.exe -Force
cargo build --release --offline                        # 再构建默认 GUI 为最终产物
Copy-Item target\release\galedeck.exe dist\GaleDeck\GaleDeck.exe -Force
```

GitHub Actions 工作流 `.github/workflows/windows.yml` 在 `windows-latest` 上执行 `cargo fmt --check`、GUI / CLI 两套 `cargo test --release --locked` 与 Release 构建，并上传 `GaleDeck.exe`、`galedeck-cli.exe` 及 ZIP 包作为 Artifact。版本变更记录见 [CHANGELOG.md](CHANGELOG.md)。

两种构建共用目标文件名，每次构建后立即复制命名。`src/backend/awcc_bridge.ps1` 通过 `include_str!` 内嵌；`GALEDECK_AWCC_SCRIPT` 只给显式测试覆盖。完整 ZIP 带 GUI、CLI、脚本源副本、许可证、README、截图与协议。

Release 验证覆盖五场景映射与旧配置兼容、曲线边界、92°C 失效安全、配置往返、CPU 范围、Worker 顺序与 CSV、内嵌桥、G 双路周期重写与漂移取回、RPM 阈值、自动防抖与手动优先、预设导出导入及坏文件拒绝、GPU 生命周期与越界拒绝；v0.5 新增智能闭环的负载前馈 / 缓降 / 曲线下限、进入退出滞回、电池不升级、高温回撤与重新确认，以及智能模式真实应用并释放 GPU 偏移的 Agent 生命周期测试；v0.6.2 新增单实例互斥量拒绝 / 释放后重获取与重复启动提示测试；v0.8.0 新增策略引擎与主题/风扇动效测试；v0.8.1 新增标题栏交互区域不被当作拖动区、页面区域不影响空白标题栏拖动、卡片圆角半径不被截断等回归测试。当前 Release 合计：**GUI 77 + 4 项通过、CLI 77 + 3 项通过，0 失败**。另有真机 CLI、GUI 截图、托盘退出、独立 NVML 回读、CUDA 基准，以及真实后端下重复启动、最小化恢复、第二个进程退出和释放后重新启动的黑盒验收。

## 架构

```text
GaleDeck.exe（Win32 / GDI+ / Per-Monitor V2 / Shell_NotifyIcon / 原生文件对话框）
   │ UI：绘制、命中、文本输入、发 Command；不直接写硬件
   ▼
Agent 单硬件线程 · 状态机 + 配置/预设/遥测 + 基线回滚
   五场景 / CPU 策略 / 防抖托管 / 智能闭环 / G 100% 320ms保活 / RPM核验 / GPU 偏移 / 防过热 / CSV
   │ trait Backend
   ├─ MockBackend（确定性模拟，不触碰硬件）
   └─ RealBackend（Windows）
        ├─ Rust 原生：Power API、CPU 计数器、电池、前台进程、nvidia-smi
        ├─ 动态加载 nvml.dll → Get/SetClockOffsets + 逐项回读
        ├─ 隐藏 PowerShell 5.1（CREATE_NO_WINDOW，无外部脚本）
        └─ System.Management → root\wmi:AWCCWmiMethodFunction（三个白名单方法）
```

- 智能控制律位于 `src/smart.rs`，为确定性纯逻辑，独立单元测试；Agent 负责读遥测、应用占空比与 CPU / GPU 档位，失败仍走既有回退与回滚。
- GUI 单实例所有权位于 `src/gui/instance.rs`，在创建后端与窗口前取得当前会话的命名内核互斥量；窗口类查找只用于唤起现有 UI，并在升级时识别尚无互斥量的旧版窗口。退出或进程崩溃时由内核释放所有权。
- 厂商 AWCC ACPI 提供程序对普通 `windows-rs` COM 代理返回拒绝，因此只有三个白名单方法走薄桥；其余原生。桥无网络、无临时落盘、退出回收。
- 更深协议、NVML 结构、智能控制参数、预设字段与状态机见 [docs/PROTOCOL.md](docs/PROTOCOL.md)。

## 兼容性与已知边界

- **已验证机型**：Dell G15 5520 / BIOS 1.44.0 / RTX 3060 Laptop / 测试时 NVIDIA 驱动 621.47。其他 G 系列 EC 档位、传感器与 boost 可能不同；非戴尔机器或缺少 AWCC 时真实 GUI 会报后端初始化失败，`--simulate` 可用于体验。
- **GPU 调频仅 NVIDIA NVML 路径**：驱动或设备不支持时 UI 显示不可用，CPU / 风扇继续工作。智能模式仍可调速风扇与已开启的 CPU 策略，GPU 写入失败会记录告警且不会伪报驱动偏移已生效；驱动当前值、请求值与是否已应用分别显示。驱动可能因功耗、温度、负载、游戏或驱动策略动态调整实际频率；回读证明偏移被接受，不等同于持续锁定或所有应用提速。软件不提供 AMD / Intel GPU 调频、电压、功耗墙、锁频或 vBIOS。
- 自动游戏的 G 仅在接通电源时触发；手动进入 G 或在「性能调校」独立应用 GPU 偏移时会按请求生效，不因电池状态自动取消，建议接通电源时使用。
- 超频收益与稳定性取决于单卡体质、散热与负载。本机短测的整数吞吐提升和温度读数不保证复制到其他机器或长时间游戏。出现驱动重置、花屏、异常高温或不稳定时，用界面关闭 / `gpu off` / `rollback` 还原；不要用其他超频工具同时改相同偏移。
- 智能模式是启发式闭环，不是模型预测，也不保证每台机器都进入高性能档：若温度达到 88°C、使用电池或驱动不支持，它会保持日常档并加强散热。GPU 利用率依赖 `nvidia-smi` 遥测；遥测缺失时按 0 处理，温度曲线与 92°C 保护仍独立生效。`nvidia-smi` 或传感器短时波动可能使负载估算变化。
- G 目标持续 100%，但厂商闭环可能令实际 RPM 随负载 / 固件不同；核验是提速反馈阈值，不保证每台机器始终精确 4800 RPM。G 不因温度降速；高负载请监控温度与噪声。
- 自动规则、托盘保活、智能闭环与温度保护仅在 Agent 正常运行时有效；OS 挂起、进程被杀、固件失灵或安全软件拦截可使保证失效。92°C 保护与缺失温度回退不适用于 G 的主动满转策略，G 本身即持续满转。
- 单实例保护只针对 GUI，按当前 Windows 登录会话隔离；有意同时运行的命令行控制与脚本不受影响。提示框出现时，重复进程只等待用户确认，不参与风扇、CPU 或 GPU 控制。
- 启动诊断日志为追加写入，当前不自动轮转或上传；`--simulate` 与 `--screenshot` 不显示恢复提示或阻塞式弹窗，避免自动化被卡住。重试 AWCC 只覆盖启动阶段，运行中桥接意外退出的自动重建留待后续版本。
- Windows 电源设置与厂商工具可能互相覆盖；CPU / GPU 指标口径与任务管理器可能略异，GPU 功耗遥测来自 `nvidia-smi`。CPU 纯重载实测说明 Windows 默认激进调度已能自动维持高频，电源调校的实际吞吐收益依设备与负载而变。
- 跨更大范围型号矩阵、代码签名证书、安装器、云同步不在当前范围。Windows 对自己的 UAC 安全桌面负责，第三方程序无法绘制或隐藏它。

## 参与贡献与许可

欢迎提交其他游匣型号的 `doctor` 输出（隐去个人信息）、温控能力、固件响应、GPU 驱动兼容与界面改进。提交前运行 `cargo fmt`、Release 测试与构建。项目以 [GPL-3.0-or-later](LICENSE) 发布；GaleDeck 是独立社区项目，与 Dell / Alienware / NVIDIA 无隶属或背书关系，不包含厂商二进制或反编译代码。

**GaleDeck** — 把性能调校交还给机器的主人。
