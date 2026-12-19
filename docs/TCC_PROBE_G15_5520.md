# TCC 只读探测报告（G15 5520 / i7-12700H）

- 日期：2026-12-19
- 设备：Dell G15 5520，i7-12700H，BIOS 1.44.0，Windows 11
- 探测性质：**只读**，未写入 BIOS、WMI、MSR、电源策略或任何硬件状态
- 工具：`galedeck tcc-probe`、`galedeck tcc-probe --json`（Phase 2 新增）

## 原始输出（文本）

```text
TCC 只读探测报告（不写入任何硬件）
  CPU: 12th Gen Intel(R) Core(TM) i7-12700H
  BIOS: 1.44.0
  root\dcim\sysman: 存在（但可能无类）
  DCIM_BIOSEnumeration: 不存在 | DCIM_ThermalInformation: 不存在
  AWCC WMI: 存在 | 热控方法: Thermal_Information, Thermal_Control, BIOSOCControl
  BIOS 侧 TCC 属性: 未发现
  ACPI 热区类: 存在 | MSR 探测: not_attempted_user_mode_only
  戴尔服务: DellClientManagementService=Running; DellConnectedServiceDelivery=Running; DellTechHub=Running
  运行时 TCC 写入接口: 未发现/未验证
  结论: 未发现可读写的运行时 TCC 接口：root\dcim\sysman 存在但未暴露 DCIM_BIOSEnumeration / DCIM_ThermalInformation；AWCC WMI 仅暴露 Thermal_Information、Thermal_Control、BIOSOCControl，没有独立 TCC 方法。Dell 文档说明 TCC offset 在 BIOS 中设置（0–15，需重启）；本项目不引入未签名内核驱动直读 MSR。因此 Phase 4 的 CPU 温度墙先走 Windows 电源/睿频上限兜底，TCC 仅保留诊断扩展点。
```

## 原始输出（JSON）

```json
{"cpu":"12th Gen Intel(R) Core(TM) i7-12700H","bios":"1.44.0","interfaces":{"dcim_sysman":true,"dcim_bios_enumeration":false,"dcim_thermal_information":false,"awcc_wmi":true,"awcc_thermal_methods":["Thermal_Information","Thermal_Control","BIOSOCControl"],"acpi_thermal_zone":true},"tcc":{"bios_attributes":[],"bios_possible_values":[],"runtime_write_verified":false,"requires_reboot":null,"msr_probe":"not_attempted_user_mode_only"},"installed_tools":[],"dell_services":["DellClientManagementService=Running","DellConnectedServiceDelivery=Running","DellTechHub=Running"],"conclusion":"未发现可读写的运行时 TCC 接口：root\\dcim\\sysman 存在但未暴露 DCIM_BIOSEnumeration / DCIM_ThermalInformation；AWCC WMI 仅暴露 Thermal_Information、Thermal_Control、BIOSOCControl，没有独立 TCC 方法。Dell 文档说明 TCC offset 在 BIOS 中设置（0–15，需重启）；本项目不引入未签名内核驱动直读 MSR。因此 Phase 4 的 CPU 温度墙先走 Windows 电源/睿频上限兜底，TCC 仅保留诊断扩展点。"}
```

## 关键观察

1. `root\dcim\sysman` 命名空间存在，但当前机器未暴露 `DCIM_BIOSEnumeration` / `DCIM_ThermalInformation` 类（未安装或未启用 Dell Command | Monitor 的 BIOS 管理接口）。
2. `root\wmi:AWCCWmiMethodFunction` 存在，方法中与热控相关的只有 `Thermal_Information`、`Thermal_Control`、`BIOSOCControl` 等通用入口；没有独立可识别的 TCC 方法。
3. `root\wmi:MSAcpi_ThermalZoneTemperature` 存在，但它只提供 ACPI 热区温度，不是 TCC 偏移接口。
4. Intel TCC offset 位于 `IA32_TEMPERATURE_TARGET`（MSR 0x1A2）的保留位段；用户态无法读取，直接访问需要内核驱动/MSR 驱动。本项目按路线图安全边界**不引入未签名内核驱动**，因此本阶段未探测 MSR，也不声称已读取到 offset 当前值。
5. Dell 官方文档（Alienware X15 R2 / X17 R2 与 M15 R4 / M17 R4 的 TCC Offset Slider 说明）给出的 TCC offset 设置路径是 BIOS（F2 → Advanced → Performance Options → TCC Activation Offset，范围 0–15，默认 0，保存后重启）。G15 5520 的 BIOS 菜单项是否存在需要人工在 BIOS 中确认，无法由当前用户态 WMI 自动证明。
6. 参考：
   - https://www.dell.com/support/kbdoc/en-bn/000198980/alienware-x15-r2-and-x17-r2-guide-to-thermal-controls-in-operating-modes-in-alienware-command-center
   - https://www.dell.com/support/kbdoc/en-re/000182146/alienware-m15-r4-alienware-m17-r4

## 结论（诚实边界）

- **未发现可安全写入的运行时 TCC 接口**；本机不能把 TCC 当作无需重启、可回读、可回滚的运行时执行器。
- 不能为了“功能看起来完整”而提供假的 TCC 滑条，也不能通过未签名内核驱动/MSR 直写绕过安全边界。
- Phase 4 的 CPU 温度墙先由 **Windows 处理器电源策略（最高频率 / 睿频 / EPP）** 兜底；该路径已由 `doctor` 验证可读写（电源 API: 是）。
- TCC 在本项目保留为：
  1. 诊断扩展点（本命令的只读能力报告）；
  2. 未来机型若通过官方接口暴露 `DCIM_BIOSEnumeration` 中的 TCC 属性，可报告“BIOS 级、需重启生效”的可选实验项（默认关闭，写入前读基线、范围校验、读回、记录恢复），**不作为默认运行时控制器**。

## 验证

- `cargo test --release --offline --locked`：45 passed（41 lib + 4 main）
- `cargo test --release --offline --locked --no-default-features`：44 passed（41 lib + 3 main）
- `galedeck tcc-probe` 与 `galedeck tcc-probe --json` 退出码均为 0，且 `src/tcc_probe.rs` 内置脚本只包含 `Get-CimClass` / `Get-CimInstance` 等只读调用，并带有禁止写调用词的单元测试。