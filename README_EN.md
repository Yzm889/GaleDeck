# GaleDeck · Native Performance Center for Dell G-Series

[English](README_EN.md) | [简体中文](README.md)

An open-source, native performance control application for **Dell G-series** laptops. GaleDeck brings firmware thermal profiles, dual-fan control, Windows processor power policies, **NVIDIA driver-level GPU clock offsets**, and **optional automatic memory cleanup** into one interface, with feedback verification, automatic scenarios, tray residency, presets, and rollback.

> **v0.9.0 · Memory auto-cleanup and automatic high-integrity launch**: adds a **Memory** page and in-process Windows cleanup inspired by Mem Reduct's scope split, threshold, and cooldown policy. Automatic cleanup is off by default and excludes both deep scopes. If the EXE or its folder carries a Low integrity label, the launcher copies it to `%LOCALAPPDATA%\GaleDeck\bin`, marks the copy High, and relaunches it with the current desktop session's high-integrity token; no manual permission changes are needed. This release also fixes the volume file-cache refresh path and AWCC / memory-cleanup access from Low-label folders.
>
> **v0.8.1 · Theme-switch click fix and modern rounded UI**: the borderless window previously classified the theme switcher inside the title bar as a caption drag area, so clicks never reached the button. Painted interactive regions now resolve as client area first; Cool Steel Blue / Crimson Blue / Ember Blue cycle normally and persist. The GDI+ radius cap of 8 px was removed: cards now use 16 px corners, with matching rounded panels, inputs, buttons, navigation items and capsule controls; Windows 11 also rounds the outer frame via DWM corner preference.
>
> **v0.8.0 · Unified thermal policy engine, manual-priority lock, and themed motion**: adds an optional **Auto** mode that chooses between Quiet / Balanced / Performance (G) from power source, load, temperature, and foreground game, with debounce and hysteresis. Every manual mode remains available: choosing one immediately locks it, and Auto never takes control back. The title bar cycles through Cool Steel Blue / Crimson Blue / Ember Blue themes and persists the choice. CPU and GPU fan icons on the Home page spin at a rate driven by measured RPM, with low overhead and reduced-motion support. If the AWCC firmware interface is unavailable, GaleDeck can still start in degraded mode while other control paths remain usable.
>
> Auto mode is not a single hard-coded fan profile. It uses temperature and load as inputs: a plugged-in foreground game or sustained heavy load can move it into Performance (G), while battery or light load returns it to Quiet / Balanced. **Manual choice always has priority; Auto never overrides an explicit selection.** The legacy `smart` configuration key and CLI command remain compatibility aliases for Auto mode.

![GaleDeck Performance Overview](docs/screenshots/v081-home-red.png)

*The image above is generated with the simulated backend and shows the Crimson Blue theme, modern rounded five-mode overview, and dual-fan state introduced in v0.8.1. The UI clearly marks “Simulated Telemetry / Simulated Backend.” Real hardware data and measurements appear below; see [live tuning screenshot](docs/screenshots/live-smart-high.png) for real-machine capture.*

Native **Rust + Win32 + GDI+**, with a windowed executable of about **1.0 MB**. No Electron, WebView2, .NET desktop framework, kernel driver, or GaleDeck system service. Source is released under GPL-3.0-or-later; the Rust side depends only on `windows 0.62.2`. GPU clock tuning is performed through `nvml.dll` supplied by the installed NVIDIA driver; no vendor binaries are bundled.

## Five Modes

| Mode | Fan and thermal policy | CPU power policy | GPU driver offset | Best for |
| --- | --- | --- | --- | --- |
| **Quiet** `quiet` | Firmware Quiet `0xA3`; falls back to Balanced when unsupported | AC: turbo off / EPP 55 / max 82%; DC: off / EPP 75 / max 72% | Not applied | Office work, media, low noise |
| **Balanced** `balanced` | Firmware Balanced `0xA0`, or the balanced ID reported by firmware | AC: standard turbo / EPP 25 / max 100%; DC: standard / EPP 50 / max 100% | Not applied | Everyday use on AC or battery |
| **Performance (G)** `gmode` | Custom `0x00`; both fans target 100%, rewritten about every 320 ms as a keep-alive, with dual-fan speedup verification | AC: aggressive turbo / EPP 0 / max 100%; DC: standard / EPP 25 / max 100% | Applies saved offsets when automatic GPU tuning is enabled; defaults are +120 / +300 MHz | Gaming, rendering, stress tests where noise is acceptable |
| **Auto** `smart` | Policy chooses Quiet / Balanced / Performance (G) and applies the corresponding thermal policy; includes debounce, hysteresis, and thermal protection | Switches with the automatic decision | Applied only when Auto selects the performance tier and automatic GPU tuning is enabled; restored after leaving it | Quiet at idle, extra performance when load arrives |
| **Manual** `manual` | Custom `0x00`; independent 30–100% fixed duty for CPU and GPU fans | Daily profile; no proactive overclocking | Not applied; entering restores any G / Auto GPU offset | Fixed loads, custom airflow, diagnostic comparisons |

- Firmware `0xAB` is kept only as capability metadata; it is not a write target for GaleDeck G mode.
- The automatic-management master switch is off by default. Clicking the **Auto** card enables the policy: the title bar shows the currently executed tier and the corresponding card is marked “Auto selected.” Clicking any other scenario, manual fan mode, or manual fan adjustment immediately disables Auto and locks the manual selection. Rules only run while the GaleDeck Agent is running; no background service is installed.
- Manual fan controls in Manual and Auto modes are separate paths: choose **Manual Fixed Speed** at the top of the Thermal Workshop to enable the two fan sliders and Apply button. Until then, the sliders and button are visibly disabled so an uncommitted draft is never mistaken for an active setting.
- **Restore Pre-Takeover State** and CLI `rollback` restore the first captured baseline for thermal policy, fan boost, CPU policy, and GPU offset. G and Auto share the same rollback baseline and do not overwrite each other's capture.

### What Makes Auto Mode Smart

1. **It selects existing modes from context instead of changing parameters behind your back.** The policy reads the foreground game, AC / battery state, load, and temperature, then selects one of Quiet, Balanced, or Performance (G) and applies that mode's complete configuration. Every decision records its reason in the log.
2. **Plugged-in games and sustained heavy load get Performance.** A foreground game on AC, or heavy load on AC with thermal headroom, selects Performance (G). Light load on battery at low temperature returns to Quiet; all other cases use Balanced. Out-of-range load, power, or temperature returns to a more conservative mode, with 92°C as a safety pullback reference.
3. **Debounce and hysteresis.** Auto switching honors `auto_delay_ms`, preventing short-lived processes, temperature noise, or momentary load from causing rapid oscillation. Failed hardware writes produce one warning once and are never reported as successful.
4. **Manual selection has highest priority.** Clicking Quiet, Balanced, Performance (G), Manual, or any manual fan control immediately disables Auto and locks the choice; the policy never takes it back. Manual and Custom intents are likewise never auto-selected.
5. **Real feedback and rollback remain intact.** Once Auto selects a mode, its writes use the same read-back verification, warnings, and rollback paths as manual selection. Leaving Performance or exiting the app restores the GPU offset and pre-takeover baseline.

## Feature Map

### 01 Performance Overview

- One screen shows the current active scenario, CPU / GPU temperatures, live fan RPM, processor load, discrete GPU power, and AC state. Trend views support temperature, RPM, and load.
- Five scenario cards: Quiet, Balanced, Performance (G), Auto, and Manual. A card is highlighted only when GaleDeck actually controls the machine. If firmware reports Custom `0x00` by itself, the UI shows neutral “Firmware Self-Managed” instead of mislabeling raw Custom as G.
- Auto mode shows the current executed tier and reason, and the matching card is marked “Auto selected.” The title bar cycles through Cool Steel Blue / Crimson Blue / Ember Blue themes and persists the choice. CPU and GPU fan icons on Home spin at a speed driven by measured RPM: faster with higher RPM, stopped below 100 RPM, saturated at 5000 RPM, and respecting `GALEDECK_REDUCED_MOTION` and the system reduced-motion setting.
- Trend views support temperature, RPM, and load. The G-mode footer and Thermal Workshop page show the same dual-fan verification status.

### 02 Thermal Workshop

- Four control sources at the top: **Firmware Managed**, **Smart Closed Loop**, **Manual Fixed Speed**, and **G Mode Full Speed**.
- Smart Closed Loop displays the six-point temperature curve, load feed-forward, live target, and performance-tier state, and retains Quiet / Normal / Strong Cooling curve presets. Legacy `curve` configuration keys and `fan curve` commands are read as the smart closed loop for compatibility.
- Manual Fixed Speed independently controls both fan paths from 30–100%; the right-side controls and **Apply Manual Speed** are enabled only in that mode. G mode uses Custom `0x00` plus 100% on both fans, rewritten about every 320 ms. Feedback verification uses the firmware RPM ceiling and pre-takeover baseline; commanded targets never masquerade as measured RPM.

![Thermal Workshop: smart closed loop and live feedback](docs/screenshots/cooling.png)

*In Auto / smart control, the manual fixed-speed area is clearly disabled and asks you to choose a control mode at the top first. After switching to Manual, both sliders, values, and **Apply Manual Speed** become enabled:*

![Thermal Workshop: manual mode enables dual fixed speeds](docs/screenshots/manual-active.png)

### 03 Scenario Center

- Five scenarios are compared side by side. Each card shows its intended context, actual thermal policy, and key settings; the detail card explains how CPU, GPU, and fans work together.
- Selecting G or the performance tier of Auto applies the saved GPU offset at the same time. Selecting Quiet, Balanced, Manual, or Auto pulling back restores the baseline.

![Scenario Center: five modes](docs/screenshots/scenarios.png)

### 04 Performance Tuning: CPU + GPU

- The left column exposes the active Windows power plan's turbo mode, Energy Performance Preference (EPP), and maximum frequency limit, with separate AC and DC drafts that are applied explicitly. No new power plan is created.
- The right column is **GPU Clock Boost**: driver support status, current core / memory offsets, automatic application toggle for G / Auto, two independent sliders, apply and restore buttons, and local measurement evidence.
- GPU defaults are **+120 MHz** core and **+300 MHz** memory. **G auto-apply** is on by default and is also used by the Auto performance tier. You can disable auto-apply independently to restore the GPU baseline immediately without affecting fan control; the manual **Apply GPU Tuning** button remains available afterward.
- Each apply first reads the driver's current values and then reads back every item after writing; values must match the request exactly. If writing the memory offset fails, the already-written core offset is rolled back and an error is reported. CPU and fan control keep working when the driver is unavailable.

![Performance Tuning: CPU and GPU](docs/screenshots/tuning.png)

### 05 Diagnostics & Logs

- Displays model, BIOS, administrator state, thermal policy / power APIs, fans and associated sensors, live temperatures, runtime logs, and warnings. CLI `doctor` also reports NVIDIA driver tunability and current offsets.

![Diagnostics & Logs](docs/screenshots/diagnostics.png)

### 06 Automation & Presets

- Four automation toggles. Automatic switching requires the context to remain stable for 3 seconds by default (1 / 2 / 3 / 5 / 10 seconds selectable) and executes once when it expires. Within the current context, a manual choice has priority and is not taken back by automatic rules.
- The game list matches the foreground `.exe` name case-insensitively, using only the basename and a 120-character limit. Added text is list data only; GaleDeck does not launch or inject into game processes.
- Closing the title-bar X hides to tray by default while sampling, CSV logging, automatic rules, fan control, G keep-alive, and GPU offsets continue. With tray residency disabled, X or tray **Hand Back Firmware and Exit** performs a graceful exit and restores the pre-takeover baseline.
- Only one GaleDeck GUI instance is allowed per Windows session. Launching again restores an existing minimized or tray window and shows a native notice that the new launch was canceled. The second process does not initialize the backend or write configuration / hardware, and exits after **OK** is clicked. CLI remains a short-lived control client that can run alongside the GUI.
- Export plain-text `.galedeck.ini` presets containing fan settings, smart curves, manual values, power drafts, GPU toggles and offsets, automation, debounce, game list, and window preferences; machine identity, telemetry history, and rollback snapshots are excluded. Import validates version, required keys, and the six-point curve before applying and saving. Legacy v0.3 presets without GPU fields import with GPU tuning disabled to avoid accidentally enabling overclocking.

![Automation & Presets](docs/screenshots/rules.png)

### 07 Memory Optimization

- One page shows physical memory pressure, available / committed memory, current usage, and cache usage, with a scope selector and **Clean Now**. Scopes include working sets, system file cache, volume file caches, modified page list, full standby list, low-priority standby list, registry cache, and combined memory lists. The selection defines manual cleanup; automatic cleanup reuses its safe subset and always excludes the two deep scopes.
- **Automatic cleanup is off by default**: threshold 75 / 80 / 85 / 90 / 95% (default 90%), minimum interval 5 / 15 / 30 / 60 / 120 minutes (default 30). When enabled, the Agent reads physical memory usage on its telemetry loop and cleans once when usage reaches the threshold and the cooldown has elapsed. Automatic runs always omit the full standby list and modified page list; both remain available for explicit manual cleanup. Every attempt resets the cooldown, so sustained high usage does not trigger repeated cleanup on each sample.
- Cleanup runs in-process through Windows system interfaces: it does not terminate processes, inject into games, or install drivers or services. Real cleanup requires elevation; missing privileges or unsupported scopes are recorded in logs and the report. Released memory is the change in physical memory usage before vs. after cleanup and can be affected by concurrent allocation, asynchronous cache reclamation, or other load.
- **Automatic recovery from Low-integrity folders**: Windows may attach a Low integrity label to downloaded files or folders. Even for an administrator account, a Low-integrity process is rejected by AWCC and volume-cache interfaces. When GaleDeck finds itself below High integrity, it copies the EXE to `%LOCALAPPDATA%\GaleDeck\bin\GaleDeck-<hash>.exe`, marks the copy High, and relaunches it using the current desktop session's high-integrity token. Normal environments still request UAC when elevation is needed. No manual folder permission changes or `icacls` commands are required.
- The screenshot below is a real-backend manual cleanup on a Dell G15 5520 (high-integrity process, automatic cleanup off). Physical memory usage went from 43% to 24%, a 3.0 GB before/after difference. Working sets, system file cache, volume caches (4/4), low-priority standby pages, registry cache, and combined memory lists completed as six items. The reclaimed amount depends on current memory activity and is not guaranteed to repeat on every run or machine.

![Memory Optimization: scopes, automatic policy, and latest cleanup](docs/screenshots/memory.png)

## Real Hardware Validation

Test machine: **Dell G15 5520, i7-12700H + RTX 3060 Laptop, Windows 11 26100, NVIDIA driver 621.47, BIOS 1.44.0**. The data below comes from the real backend, not UI simulation.

### v0.7.0: Startup Diagnostics and Recovery

- An interactive startup failure records version, EXE path, working directory, and error text to `%LOCALAPPDATA%\GaleDeck\logs\startup.log`; the dialog offers **Retry / Cancel**, and Retry reruns the complete startup sequence (backend initialization, single-instance check, and window creation) inside the same process.
- The PowerShell AWCC bridge no longer discards stderr: each connection attempt appends a timestamp marker, and script initialization or CLR errors go to `awcc-bridge-stderr.log` in the same folder, complementing six backoff retries when diagnosing `Access denied`.
- In non-simulated, non-screenshot GUI startup, a parseable `rollback.ini` triggers a native confirmation dialog explaining that the previous takeover may not have been released. **Yes** immediately sends `Restore` to the Worker; **No** keeps the state for later manual restoration.
- Release builds and unit tests cover startup argument detection, error copy, log append, log directory creation, and the recovery-prompt toggle. Full counts are in “Build and Testing” below.

### v0.6.2: Single-Instance Protection and Duplicate-Launch Notice

- Release GUI minimized under the real backend and real telemetry; launching the same EXE again restored the original minimized instance, while the second process waited and displayed the native notice titled “GaleDeck · An Instance Is Already Running.” The text confirmed “GaleDeck is already running. No need to launch it again.” and explained that this launch was canceled, preventing multiple instances from controlling fans and GPU simultaneously.
- After **OK**, the second process exited with code 0 while the first instance kept sampling as the only GUI. After a normal exit of the first instance, a third launch succeeded and exited normally, proving the mutex is released with process lifetime and leaves no stale ownership after crash or exit.
- Automated regressions add two tests: a named mutex rejects a second holder and can be reacquired after release; the notice text explicitly reports the existing instance and canceled launch. Release total was **22 passed / 0 failed**.

![v0.6.2 real machine: native notice on second launch](docs/screenshots/single-instance-notice.png)

### v0.6.1: Application Icon and Tray

- Multi-size `RT_GROUP_ICON` resources ship inside the binary; Explorer, title bar, taskbar, and notification area use the same artwork without external icon files or an installer.
- Tray icons use embedded 16/20/24/32 px resources loaded at the current system small-icon size, and handles are released on exit. Failed first registration retries every 500 ms; after Explorer restarts, `TaskbarCreated` triggers re-registration.
- Real-machine checks covered embedded icons, window and taskbar appearance, tray context menu, continued sampling after hiding to tray, restoring the window, graceful exit, and firmware hand-back.

### v0.6.0: New UI Real-Machine Regression

- Native Release GUI completed a G-mode session on the real backend; screenshots showed the Dell G-series model, BIOS 1.44.0, real temperatures, and real load. `GALE 0.6.0`, G selected state, and “Currently Active” sit at the top-right of the card without overlapping the footer. At 85°C CPU, the value and gauge ring turn amber; other normal telemetry stays neutral.
- An independent NVML probe during the same session read core **+120 MHz** and memory **+300 MHz**; after the screenshot session exited, the probe read **0 / 0**, the rollback file was cleared, and no process remained. The redesign did not change v0.5's verified five-mode control, smart loop, or safety pullback logic.

![v0.6.0 real machine: G-mode overview in instrument style](docs/screenshots/live-v060-gmode.png)

### v0.5.0: Smart Mode Automatic Tuning and Pullback

- **Pure GPU CUDA load with GUI running**: after continuous sampling by an independent NVML probe and `nvidia-smi`, a 22-second CUDA integer benchmark started at 4.5 seconds. Initial offsets were 0 / 0; about 5.3 seconds later the probe steadily read core **+120 MHz** and memory **+300 MHz**, while GPU clock was about 2,017–2,032 MHz, memory reported 7,151 MHz, utilization was 97–98%, power was about 115–121 W, and GPU temperature was about 68–70°C. The GUI screenshot showed “Smart Mode / High-Performance Tier / Firmware Thermal Policy 0x00 · Smart Closed Loop · High-Performance Tier” with real temperatures, load, and power.
- That CUDA run completed **858.73 × 10⁹ thread iterations/sec** (another run: 860.48 × 10⁹), confirming the same compute workload executed after smart-mode promotion. This is not a same-run strict A/B against stock offsets, so the difference cannot be attributed entirely to the offset; see the controlled stock / overclock comparison in the v0.4.0 section below.
- Under load, CPU temperature was about 62–64°C and GPU about 68–70°C, so the 88°C pullback did not trigger; fan target was about **88–89%** and measured RPM about **4,470–4,626**. Compared with G's fixed 100% target, the smart mode chose lower airflow while retaining the performance tier, as determined by load feed-forward, the curve lower bound, and thermal headroom rather than rated full speed.
- **Automatic pullback after load ends**: after another 22-second GPU load with GUI still running, the probe read **0 / 0** about 3 seconds later without exiting the app. Target duty began ramping down from 89%, while measured RPM fell more slowly due to mechanical inertia. After exiting, an independent read-back was still 0 / 0, with no leftover overclock.
- **High-temperature pullback**: under simultaneous 20-thread CPU + CUDA GPU load, CPU temperature reached 88–90°C; the smart mode left the performance tier and GPU offsets returned to 0 / 0, while feed-forward kept fan target at 90% and measured about **4,728 / 4,773 RPM**. The UI showed the daily tier rather than performance, proving thermal protection outranks performance. Another screenshot is at `docs/screenshots/live-smart-daily.png`.
- **Driver safety**: +120 / +300 read-write and rollback were verified by independent NVML probes in v0.4.0; the v0.5.0 real-machine session is recorded in `docs/screenshots/live-smart-high.png`. Disabling auto GPU tuning, manual restore, leaving G / smart performance tier, and graceful tray exit all use read-back confirmation and restoration. Forced termination, bluescreen, power loss, or OS suspend cannot execute restoration; use `rollback` / `gpu off` after restart.

![v0.5.0 real machine: smart mode enters performance tier under CUDA load](docs/screenshots/live-smart-high.png)

*Real hardware screenshot: under pure GPU CUDA load, CPU about 63°C and GPU about 68°C with discrete GPU power about 119 W; the UI shows smart mode performance tier while the independent probe continuously reads +120 MHz core / +300 MHz memory.*

### v0.4.0: GPU Driver Clock Tuning and Controlled Throughput Gain

- Legacy private NVAPI write methods returned `NVAPI_NOT_SUPPORTED`; GaleDeck uses `nvml.dll` `nvmlDeviceGetClockOffsets` / `nvmlDeviceSetClockOffsets`, reading each value back after applying it. Both GUI and CLI can apply and restore offsets, and processes recover the first recorded baseline across launches.
- Independent CUDA Driver API integer benchmark: sm_86, 180×256 threads, 50,000 iterations per thread, 12 seconds; both runs stayed at P0 with GPU utilization near 99% and no other heavy load.

| Metric | Stock offset 0 / 0 | Core +120 / memory +300 MHz | Change |
| --- | ---: | ---: | ---: |
| Completed thread-iteration throughput | 740.35 × 10⁹ / sec | 894.98 × 10⁹ / sec | **+20.9%** |
| Average graphics clock | 1,915.65 MHz | 2,047.36 MHz | +6.9% |
| Reported average memory clock | 7,001 MHz | 7,151 MHz | +150 MHz |
| Average GPU power | 114.70 W | 121.14 W | +6.44 W |
| Average GPU temperature | 67.4°C | 64.5°C | Short-run variance; not a claim that overclocking runs cooler |

- This is a **fixed-workload, short-duration, single-machine** result proving the driver offset takes effect and improves throughput for this compute workload. It does not imply the same percentage gain for all games, GPUs, or long-duration stability. Silicon quality, power limits, thermal limits, and driver version all affect actual clock.
- The local driver reports a wider editable range; GaleDeck uses a conservative UI and automatic-policy range: **core −100…+200 MHz, memory −200…+600 MHz**. Acceptance plus read-back consistency is the criterion for success, not a guarantee that the chip stays pinned at that clock.
- The app does not write GPU voltage, raise power limits, lock clocks, or modify vBIOS. CPU power policy only adjusts Windows' public turbo mode, EPP, and maximum frequency limit. Pure CPU stress tests showed Windows' default scheduler already maintains high clocks, so CPU tuning is not advertised as a large throughput gain.

![v0.4.0 real machine: G mode applied and read back GPU offsets](docs/screenshots/live-tuning-gmode.png)

### v0.3.0 Retained: Direct Fan Control, Feedback Verification, and Tray

![Real-machine G-mode feedback verification](docs/screenshots/live-gmode.png)

- Real backend G mode: Custom `0x00`, both targets 100%; this screenshot showed CPU fan **4,228 RPM** and GPU / system fan **3,973 RPM**, with “G 100% Direct Drive · Dual-Fan Speedup Verified.” Longer and heavier runs recorded 4,500–4,830 RPM; no sample is guaranteed to equal the rated 4800 exactly.
- Feedback thresholds derive from firmware ceiling and pre-takeover baseline: when the baseline is not near the ceiling, expected target is `max(80% ceiling, baseline + 300 RPM)`; when baseline already exceeds 90% of ceiling, only a clear drop is flagged. After about 8 seconds, a side that misses the threshold shows its measured peak and a warning.
- Real tray test: `WM_CLOSE` hid the window while the process, bridge, CSV, and 100/100 duty continued. Restoring the window preserved data, and tray exit through the shared path shut down cleanly within seconds with firmware restored and RPM decaying mechanically.
- Self-drawn window uses Per-Monitor V2; at 125% scaling, document screenshots output native 1800×960. Hidden PowerShell has no visible window.

## Quick Start

1. Download the v0.9.0 standalone `GaleDeck.exe` (about 1.0 MB) from [Releases](https://github.com/Yzm889/GaleDeck/releases/latest) and place it in any ordinary writable folder. No installer or companion files are required. The release page also provides the complete win64 package and source archive.
2. Double-click `GaleDeck.exe`; native UAC is requested when hardware writes are needed. To explore the UI only, run `GaleDeck.exe --simulate` — it requests no elevation and writes no hardware. When the folder or file carries a Low integrity label, the v0.9.0 build copies itself to `%LOCALAPPDATA%\GaleDeck\bin` and relaunches at high integrity without manual permission changes.
3. The release GUI uses the Windows GUI subsystem. The AWCC bridge script is compiled into the EXE and runs hidden in memory through Windows PowerShell 5.1 `System.Management`; no visible console, Python, or .NET SDK is needed.
4. Start with **Diagnostics & Logs**. Quiet / Normal validate firmware profiles; G applies the aggressive CPU policy, 100% dual fans, and GPU offset together. Auto starts conservative and escalates when load is high and thermal headroom exists. Close other vendor overclocking / tuning utilities first to avoid overriding each other.
5. To stop keep-alive and clock tuning, right-click the tray icon and choose **Hand Back Firmware and Exit**, then wait for baseline restoration. By default X only hides to tray; after disabling tray residency in **Automation & Presets**, X exits directly.

The complete ZIP also includes the matching `galedeck-cli.exe`. The standalone `GaleDeck.exe` is a GUI and does not print CLI output to a terminal.

> The v0.9.0 release package includes Memory Optimization, Low-label self-healing launch, and the volume-cache fix.

## Command-Line Client

Shipped as `galedeck-cli.exe`; `--simulate` touches no hardware. **Subcommand first, common options after.**

```text
galedeck-cli status [--json] [--simulate] [--data-dir DIR]
galedeck-cli doctor [--simulate] [--data-dir DIR]
galedeck-cli scenario <quiet|balanced|gmode|smart|manual> [--simulate]
galedeck-cli fan firmware | manual <cpu%> <gpu%>
galedeck-cli fan curve [--preset quiet|balanced|performance] [--duties a,b,c,d,e,f]
galedeck-cli power [show] | preset <quiet|balanced|gmode|saver> | set [options]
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
# Simulated self-check; no hardware touched
.\galedeck-cli.exe doctor --simulate --data-dir .\data
.\galedeck-cli.exe status --json --simulate
.\galedeck-cli.exe scenario smart --simulate
.\galedeck-cli.exe scenario manual --simulate
.\galedeck-cli.exe gpu set 120 300 --simulate
.\galedeck-cli.exe gpu off --simulate

# Real machine (elevated terminal; actually writes tuning)
.\galedeck-cli.exe gpu show
.\galedeck-cli.exe gpu set 120 300
.\galedeck-cli.exe gpu off
.\galedeck-cli.exe rollback
```

The CLI is a short-lived control / diagnostic client. `scenario smart` is a compatibility entry for Auto mode and triggers an immediate decision, but once the process exits there is no background controller to keep sampling and adjusting; keep the GUI running for continuous Auto control, automatic switching, and tray keep-alive. `scenario gmode` writes thermal and CPU policies and applies the GPU offset according to saved settings; `gpu set` immediately writes to the NVIDIA driver and saves the preference. **The driver retains GPU offsets after the CLI process exits**; restore with `gpu off`, `rollback`, or a graceful GUI exit. Legacy `saver` input is accepted as a compatibility alias for smart / Auto mode; `fan curve` remains compatible with the smart closed loop.

## Data and Recovery

Default data directory: `%LOCALAPPDATA%\GaleDeck`; override with `--data-dir DIR`.

| Path | Contents |
| --- | --- |
| `config.ini` | v7 configuration: automation, debounce, game list, tray, telemetry, fan mode, smart curve, manual values, CPU power drafts, GPU toggle and offsets, polling interval, theme, and memory cleanup policy (`memory_auto`, `memory_threshold`, `memory_interval_min`, `memory_mask`) |
| `rollback.ini` | First-captured profile, per-fan boost, CPU policy, and original GPU offsets; cleared after successful restoration |
| `telemetry\telemetry-YYYY-MM-DD.csv` | Daily appended live telemetry; disable recording to stop |
| `exports\galedeck-cli-*.csv` | `export` output; GUI session CSV uses a save dialog |
| `logs\startup.log` | GUI startup-failure diagnostics: time, version, EXE path, working directory, and error text, appended per attempt |
| `logs\awcc-bridge-stderr.log` | PowerShell AWCC bridge stderr and per-attempt markers for diagnosing initialization failures |

- Legacy v4 configs remain readable; `fan_mode=curve` and `curve_name=balanced` are interpreted as the smart closed loop / normal curve and rewritten to the new names when saved. Restoration returns GaleDeck's first pre-takeover baseline, not a factory reset.
- Memory cleanup policy (automatic toggle, threshold, minimum interval, and scope mask) is machine-local and excluded from tuning presets. Automatic cleanup is off by default; the default safe mask is `0xE7`.
- While hidden by **X**, Agent, keep-alive, smart control, and GPU offsets continue. **Tray Exit** queues `QuitGracefully`, restores the baseline, reports `Stopped`, and destroys the window with a 3-second fallback.
- Forced termination, power loss, bluescreen, or OS suspend cannot perform automatic restoration; hardware or driver may retain the last values. On the next interactive GUI launch with a valid `rollback.ini`, a **“Unrestored Hardware State Found”** prompt appears: **Yes** immediately returns thermal policy, fan boost, CPU policy, and GPU offsets to baseline; **No** keeps the current state. You can also use `rollback` / **Restore Pre-Takeover State** at any time, or `galedeck-cli.exe gpu off` to restore only the GPU offsets. High RPM after exit may simply be mechanical inertia.

## Build and Testing

Windows 10/11 x64, Rust 1.82+, MSVC Build Tools; validated with Rust 1.100.1 and an offline Cargo cache. At runtime, GPU tuning requires an NVIDIA driver exposing the relevant NVML entry points; other devices show it as unavailable.

```powershell
cargo fmt --check
cargo test --release --offline --no-default-features   # CLI feature tests
cargo test --release --offline                         # default GUI feature tests
cargo build --release --offline                        # default GUI, Windows subsystem
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck.exe -Force
cargo build --release --offline --no-default-features  # console CLI
Copy-Item target\release\galedeck.exe dist\GaleDeck\galedeck-cli.exe -Force
cargo build --release --offline                        # rebuild default GUI as final artifact
Copy-Item target\release\galedeck.exe dist\GaleDeck\GaleDeck.exe -Force
```

The optional GitHub Actions workflow `.github/workflows/windows.yml` runs `cargo fmt --check`, both `cargo test --release --locked` suites, and a Release build on `windows-latest`, uploading `GaleDeck.exe`, `galedeck-cli.exe`, and a ZIP as artifacts. See [CHANGELOG.md](CHANGELOG.md) for version history.

Both builds share the same output target filename, so each build is copied immediately. `src/backend/awcc_bridge.ps1` is embedded via `include_str!`; `GALEDECK_AWCC_SCRIPT` is only for explicit test overrides. The complete ZIP contains GUI, CLI, script source copy, license, README, screenshots, and protocol docs.

Validation covers five-scenario mapping and legacy config compatibility, curve bounds, 92°C failsafe, config round-trip, CPU ranges, Worker ordering and CSV, embedded bridge, G dual-path periodic rewrite and drift recovery, RPM thresholds, automatic debounce and manual priority, preset export / import and malformed-file rejection, GPU lifecycle and out-of-range rejection. v0.5 added smart-loop load feed-forward / ramp-down / curve floor, entry and exit hysteresis, battery non-escalation, thermal pullback and re-confirmation, plus Agent lifecycle tests for applying and releasing GPU offsets. v0.6.2 added single-instance mutex rejection / reacquisition and duplicate-launch notice tests. v0.7.0 added startup argument detection, startup-failure copy, startup-log append, log-directory creation, AWCC startup backoff, and the pending-rollback prompt toggle. v0.8.0 added the policy engine (`src/policy.rs`, 23 pure-logic tests including Auto decisions, manual lock, dwell, and failsafe metadata), theme remapping tests, fan-animation math tests, Auto command / manual-lock tests, and theme persistence round-trip tests. v0.8.1 fixed title-bar action regions being classified as caption drag, added two window hit-test regression tests, and removed the 8 px GDI+ corner-radius cap with a radius regression test. Memory cleanup adds nine tests covering struct ABI layouts, the safe mask, threshold / cooldown gating, simulated release, config bounds, and the Agent automatic policy. Current tests (Release build, `--locked --offline`): library tests for both GUI and CLI report **85 passed / 0 failed / 1 ignored**; entry-point tests report 4 passed for GUI and 3 for CLI, all passing. The ignored test is the explicit opt-in real-memory smoke test. Real-hardware validation: a high-integrity manual cleanup went from 43% to 24%, a 3.0 GB before/after difference, with 4/4 volume caches refreshed. Additional acceptance covers CLI, GUI screenshots, tray exit, independent NVML read-back, CUDA benchmark, duplicate launch, minimized restore, second-process exit, post-release relaunch, and low-priority standby reclamation in a separate elevated process: one run dropped physical memory usage by 17 MB, while a repeat reported 0 B, consistent with release figures varying with system activity.

## Architecture

```text
GaleDeck.exe (Win32 / GDI+ / Per-Monitor V2 / Shell_NotifyIcon / native file dialogs)
   │ UI: drawing, hit testing, text input, Command dispatch; never writes hardware directly
   ▼
Agent single hardware thread · state machine + config/presets/telemetry + baseline rollback
   Five scenarios / CPU policy / debounced automation / thermal policy / G 100% 320ms keep-alive / RPM verification / GPU offsets / memory cleanup / overheat protection / CSV
   │ trait Backend
   ├─ MockBackend (deterministic simulation, no hardware access)
   └─ RealBackend (Windows)
        ├─ Native Rust: Power API, CPU counters, battery, foreground process, nvidia-smi, NtSetSystemInformation / volume flush
        ├─ Dynamically loaded nvml.dll → Get/SetClockOffsets + per-item read-back
        ├─ Hidden PowerShell 5.1 (CREATE_NO_WINDOW, no external script)
        └─ System.Management → root\wmi:AWCCWmiMethodFunction (three allow-listed methods)
```

- The automatic policy engine lives in `src/policy.rs` as deterministic pure logic with dedicated unit tests; the Agent reads telemetry and applies duties, CPU policy, and GPU tiers, while failures still follow the existing fallback and rollback paths. The legacy smart control law remains in `src/smart.rs` for the adaptive cooling path.
- Memory cleanup lives in `src/memory.rs` and borrows Mem Reduct's scope / bitmask split plus threshold-and-cooldown policy. The Agent Worker calls `run_memory_policy()` after each telemetry round; when automatic cleanup is enabled and physical memory usage reaches the threshold with the cooldown elapsed, it cleans only the configured safe scopes on the Worker thread, then publishes the report and logs. The automatic path forcibly removes the full standby list and modified page list without changing the saved manual mask; failed items and unavailable memory privileges are recorded individually.
- GUI single-instance ownership lives in `src/gui/instance.rs`, acquiring a named kernel mutex for the current session before creating the backend and window. Window-class lookup is used only to bring up an existing UI and to recognize older-version windows without a mutex during upgrades. The kernel releases ownership on exit or crash.
- The vendor AWCC ACPI provider rejects the ordinary `windows-rs` COM proxy, so only the three allow-listed methods cross a thin bridge; everything else is native. The bridge has no network access, writes no temporary files, and is cleaned up on exit.
- Deeper protocol, NVML structures, control parameters, preset fields, and state machines are documented in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Compatibility and Known Boundaries

- **Validated model**: Dell G15 5520 / BIOS 1.44.0 / RTX 3060 Laptop / NVIDIA driver 621.47 at test time. Other G-series EC profiles, sensors, and boost limits may differ. On non-Dell machines or systems without AWCC, the real GUI reports backend initialization failure; `--simulate` remains available to explore the UI.
- **GPU tuning uses only the NVIDIA NVML path**: when the driver or device lacks support, the UI marks it unavailable while CPU / fan control continue. Smart / Auto modes can still control fans and enabled CPU policy; a failed GPU write logs a warning and never falsely claims the offset took effect. Driver current values, requested values, and applied state are shown separately. The driver may dynamically adjust actual clock due to power, temperature, load, game, or driver policy; read-back proves the offset was accepted, not a permanent clock lock or a speedup in every application. No AMD / Intel GPU tuning, voltage control, power-limit changes, clock locking, or vBIOS modification is provided.
- **Memory cleanup depends on Windows system interfaces and privileges**: real cleanup requires elevation and enables memory privileges on the thread token; missing privileges or unsupported scopes fail and are recorded, while the simulated backend's released amount is a deterministic demo value. The full standby list and modified page list are explicit manual deep scopes excluded from automatic cleaning; purging standby pages may make later file reads hit disk again, and flushing modified pages may raise disk I/O. Releasing memory does not guarantee a higher game frame rate or less stutter, and repeated cleanup does not push usage below the system's real working set.
- Automatic game detection only selects G when connected to AC. Manually selecting G or independently applying GPU offsets in Performance Tuning takes effect as requested and is not automatically canceled on battery; using AC is recommended.
- Overclocking gains and stability depend on the individual GPU, cooling, and workload. The local short integer-throughput gain and temperature readings are not guaranteed on other machines or in long gaming sessions. If a driver reset, visual artifacts, abnormal temperature, or instability occurs, turn tuning off in the UI or use `gpu off` / `rollback`; do not run another overclocking tool that modifies the same offsets simultaneously.
- Smart / automatic control is heuristic rather than model-predictive and does not guarantee entering the performance tier on every machine. At 88°C, on battery, or with unsupported driver paths it stays in the daily tier and strengthens cooling. GPU utilization depends on `nvidia-smi` telemetry; when telemetry is missing it is treated as 0, while the temperature curve and 92°C protection still apply independently. Short fluctuations in `nvidia-smi` or sensors can change load estimates.
- G targets 100% continuously, but the vendor closed loop may vary actual RPM by load / firmware; verification is a speedup-feedback threshold and does not guarantee exactly 4800 RPM on every machine. G does not throttle down with temperature; monitor temperature and noise under heavy load.
- Automation rules, tray keep-alive, closed-loop control, and thermal protection are active only while the Agent runs normally. OS suspend, process termination, firmware failure, or security software interception can invalidate them. The 92°C protection and missing-temperature fallback do not apply to G's explicit full-speed policy, which already commands full speed.
- Single-instance protection applies only to the GUI and is isolated per Windows logon session; intentional CLI control and scripts running alongside are unaffected. While the duplicate-launch notice is shown, the second process only waits for confirmation and does not control fans, CPU, or GPU.
- Startup diagnostic logs are appended and are not rotated or uploaded automatically. `--simulate` and `--screenshot` suppress recovery prompts and blocking dialogs so automation cannot get stuck. AWCC retry covers the startup phase; automatic bridge reconstruction after an unexpected runtime exit is left for a future release.
- Windows power settings and vendor tools may override each other; CPU / GPU metric definitions can differ slightly from Task Manager, and GPU power telemetry comes from `nvidia-smi`. Pure CPU stress testing indicates Windows' default aggressive scheduler already maintains high clocks, so actual throughput gains from CPU tuning vary by device and workload.
- Broader model-matrix validation, code-signing certificates, an installer, and cloud sync are out of current scope. Windows is responsible for its own UAC secure desktop; third-party applications cannot draw on or hide it.

## Contributing and License

Contributions are welcome: `doctor` output from other G-series models (with personal information removed), thermal-capability findings, firmware behavior, GPU driver compatibility, and UI improvements. Before submitting, run `cargo fmt`, Release tests, and a Release build. The project is released under [GPL-3.0-or-later](LICENSE). GaleDeck is an independent community project, not affiliated with or endorsed by Dell / Alienware / NVIDIA, and contains no vendor binaries or decompiled code.

**GaleDeck** — give performance tuning back to the owner of the machine.
