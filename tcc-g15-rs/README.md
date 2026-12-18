# tcc-g15-rs

用 Rust 重写的 **Dell G15 散热控制中心**（原项目：[mingzun09/tcc-g15](https://github.com/mingzun09/tcc-g15)）。

界面使用 `eframe/egui`，直接调用 Dell AWCC / DDV WMI 接口，不依赖 Python。
支持简体中文 / English、系统托盘、温度保护，以及**未接通电源时根据放电功率和剩余电量动态估算剩余续航**。

![界面截图](docs/screenshot.png)

## 功能

- **双主题皮肤一键切换**：内置「精密遥测（240° 环形温度仪表 + 60 秒实时温度折线图 + 阈值参考线 + G 模式火焰高能态联动）」与「Win11 原生（顶部模式控制条 + 大字号胶囊温控条 + 柔和暗灰卡片）」两套全新 UI，主界面与悬浮监控条实时同步切换
- 切换散热模式：均衡 / G 模式 / 自定义（支持托盘右键菜单直接切换，切入自定义模式时自动应用已保存转速）
- **F9 / G 键切换 G 模式**（全局热键，等价于原 Python 版）
- 单实例互斥锁：重复启动时自动唤起已有窗口，避免多托盘图标与热键冲突
- 显示 CPU / GPU 型号（优先识别独显，规避 WMI 4GB 显存溢出）、实时温度、60 秒趋势折线与风扇转速
- 独立安全温控色阶：CPU（85/95 °C）、GPU（72/85 °C）与锂电池（40/45 °C）各自使用准确的告警色阶
- 自定义模式下调节两路风扇转速（0–120）
- 温度保护：超过阈值持续 8 秒后自动切到 G 模式，温度恢复正常 60 秒后自动切回（自动过滤驱动异常尖峰读数）
- 电池面板：
  - 充电功率 / 放电功率分开展示
  - 电池温度、电量、健康度、设计/满电容量、循环次数、化学体系、生产日期
  - **动态剩余续航**：仅在未接通电源、电池放电时显示
- 任务栏与监控条：
  - 托盘、窗口、EXE 和安装快捷方式统一使用内嵌的多尺寸 G15 图标
  - 透明圆角悬浮监控条（跟随所选皮肤在胶囊/Win11 面板风格间切换）：CPU / GPU 温度、电池电量与温度、电源状态；**未接通电源时**显示放电功率和动态续航
  - 监控条跟随 Windows 文本大小及显示器 DPI；拖动调整位置，双击打开主界面，右键可归位或隐藏；主界面底部和托盘菜单可开关
  - 主窗口隐藏后继续更新，检测到主屏幕全屏应用/无边框全屏游戏时自动隐藏监控条（点击桌面不会误隐藏）
  - 托盘悬停提示和窗口标题同样包含温度及电池状态，接通电源时不显示放电续航
- 系统托盘：悬停显示 CPU/GPU 温度、RPM、电池温度、放电功率、续航和模式；左键打开主界面，右键直接切换散热模式与监控条
- Windows Toast 通知：切换散热模式（含 F9/G 键和温度保护触发/恢复）时弹出系统通知
- 字体缩放：跟随 Windows“设置 → 辅助功能 → 文本大小”，优先加载 Segoe UI + 微软雅黑清晰字体
- 关闭窗口可最小化到托盘
- 开机自启动：使用计划任务以最高权限启动，避免每次登录弹 UAC
- 提供 Windows 安装程序（Inno Setup）
- 中英文界面，默认跟随 Windows 显示语言，也可在界面右上角切换
- 启动时自动请求管理员权限（WMI 热控接口需要）

## 电池循环次数

标准 WMI 和 Windows 电池驱动的 `CycleCount=0` 可能表示驱动不支持计数器。程序不会因此跳过 Dell DDV 查询：会核对活动电池实例、验证 DDV 电池槽位，并在需要时只读查询原生电池设备。无可信计数时显示“循环次数：未提供”，而不是误报 0。对于确认存在的 Dell 电池明确返回的有效 0，会保留真实零值；多电池关联有歧义时不猜测。

循环次数表示累计等效满容量放电，不是插拔充电器的次数。软件无法恢复固件未公开的历史计数，也不会根据插拔虚构次数。静态电池参数每 60 秒刷新一次。

## 动态续航计算

仅在 `AC 未接通` 且 `电池正在放电` 时计算：

```text
剩余续航(h) = 剩余电量(Wh) / 平滑放电功率(W)
```

放电功率使用指数滑动平均（时间常数 20 秒）抑制瞬时抖动：

```text
P_smooth = P_smooth + (1 - exp(-dt / 20s)) * (P_now - P_smooth)
```

- 放电功率小于 0.3 W 时不做估算，避免待机/空载时出现异常大的数字
- 结果限制在 0–48 小时
- 接通电源或充电时显示“已接通电源”，不显示续航
- 每 1 秒更新一次状态，电池数据每 2 秒刷新一次

续航值会随着功耗变化实时变化；它不是 Windows 自带的“剩余时间”字段，而是由电量与实测放电功率计算得到。

## 运行

直接运行 `tcc-g15-rs.exe`，程序会通过 UAC 自动请求管理员权限。

> 未签名的 exe 首次运行时，Windows 可能提示“此文件没有包含有效的数字签名”。点击“运行”即可，程序本身不含网络下载或安装行为。

配置文件位置：

```text
%APPDATA%\tcc-g15-rs\config.json
```

语言也可用命令行强制指定：

```bat
tcc-g15-rs.exe --lang zh
tcc-g15-rs.exe --lang en
```

### 安装程序

运行 `tcc-g15-rs-0.2.0-setup.exe` 安装到 `Program Files\TCC-G15-Rust`，并创建开始菜单/桌面快捷方式。安装向导中的“开机自启动”选项会创建计划任务；卸载时会自动删除该任务。

### 开机自启动

Rust 版使用 **Windows 计划任务** 而不是注册表 Run 键：

- 任务名：`TCC_G15_RS`
- 登录时触发，`HighestAvailable` 权限运行
- 启动参数 `--minimized`，启动后直接进入托盘
- 避免每次登录都弹出 UAC

可以在主界面底部勾选“开机自启动”，也可以手动执行：

```bat
tcc-g15-rs.exe --enable-autostart
tcc-g15-rs.exe --disable-autostart
```

`--minimized` 可让程序启动后隐藏到托盘。

### 无管理员权限预览界面

用于 UI 调试/截图（不连接真实硬件，显示示例数据）：

```bat
set TCC_G15_DEMO=1
tcc-g15-rs.exe
```

## 从源码构建

需要 Rust 1.95+（edition 2024；当前 egui/eframe 的最低要求）。Windows 上可选：

### 方案 A：GNU 工具链

- `rustup default stable-x86_64-pc-windows-gnu`
- 安装 MinGW-w64 工具链（需要 `dlltool.exe`、`windres.exe`、`gcc.exe`），例如 [w64devkit](https://github.com/skeeto/w64devkit)
- 将 MinGW 的 `bin` 加入 `PATH`

### 方案 B：MSVC 工具链

- 安装 Visual Studio Build Tools（C++ 桌面开发工作负载）
- `rustup default stable-x86_64-pc-windows-msvc`

然后：

```bat
cargo build --release
```

产物：

```text
target\release\tcc-g15-rs.exe
```

## 项目结构

```text
src/
  main.rs      启动、单实例锁、管理员权限、窗口/图标
  app.rs       双主题 egui 主界面、托盘模式切换、G 键、温度保护、续航显示
  theme.rs     精密遥测 / Win11 Fluent 双主题视觉配色与 egui 样式
  widgets.rs   自绘矢量环形仪表、实时温度折线图、胶囊进度条、开关与分段按钮
  monitor.rs   透明圆角双皮肤悬浮监控条与全屏检测
  gkey.rs      Dell F9 / G 键全局热键
  backend.rs   后台 WMI 轮询线程与批处理命令通道
  awcc.rs      AWCCWmiMethodFunction 热控/风扇接口与异常值过滤
  battery.rs   标准 ACPI 电池 WMI + Dell DDV WMI + 续航估算
  hardware.rs  CPU / 独显优先 GPU 型号检测
  config.rs    原子写入配置读写（含主题皮肤持久化）
  i18n.rs      中英文文案
```

## 已知限制 / 未移植功能

- Windows 通知中心若关闭“通知”或“专注助手”开启，Toast 不会显示。
- Windows 通知区域的图标槽位固定为方形，不能用一个宽图标占多个位置；横向数据使用独立的任务栏上方监控条，不修改 Explorer 内部布局。它不占任务栏按钮，可拖到其他位置；重启后默认回到主屏任务栏上方。
- 循环次数取决于电池固件是否公开。标准驱动的零值不能确认真实零次；无可信来源时显示“未提供”。
- 电池温度、电流等 DDV 字段需要管理员权限；非管理员运行时温度会显示 `--`，功率/电量仍可通过标准 WMI 读取。
- F9/G 键热键占用了虚拟键 `0x80`，与原 Python 版相同；如果旧版仍在运行，可能提示热键注册失败，退出旧版即可。
- 仅支持 Windows 10/11。

## 致谢

- 原项目：[AlexIII/tcc-g15](https://github.com/AlexIII/tcc-g15)，以及 `mingzun09/tcc-g15`
- Dell DDV WMI 字段参考 Linux `dell-wmi-ddv` 文档
- 界面使用 [egui / eframe](https://github.com/emilk/egui)

## License

GPL v3，见 [LICENSE](LICENSE)。
