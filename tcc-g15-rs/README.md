# tcc-g15-rs

用 Rust 重写的 **Dell G15 散热控制中心**（原项目：[mingzun09/tcc-g15](https://github.com/mingzun09/tcc-g15)）。

界面使用 `eframe/egui`，直接调用 Dell AWCC / DDV WMI 接口，不依赖 Python。
支持简体中文 / English、系统托盘、温度保护，以及**未接通电源时根据放电功率和剩余电量动态估算剩余续航**。

![界面截图](docs/screenshot.png)

## 功能

- 切换散热模式：均衡 / G 模式 / 自定义
- **F9 / G 键切换 G 模式**（全局热键，等价于原 Python 版）
- 显示 CPU / GPU 型号、温度和风扇转速
- 紧凑界面，布局参考原版 tcc-g15；窗口放大时字体和控件同步放大
- 自定义模式下调节两路风扇转速（0–120）
- 温度保护：超过阈值持续 8 秒后自动切到 G 模式，温度恢复正常 60 秒后自动切回
- 电池面板：
  - 充电功率 / 放电功率分开展示
  - 电池温度、电量、健康度、设计/满电容量、循环次数、化学体系、生产日期
  - **动态剩余续航**：仅在未接通电源、电池放电时显示
- 任务栏显示：
  - 托盘图标实时绘制 CPU / GPU 温度数字
  - 托盘提示和窗口标题包含 CPU/GPU 温度、电池温度，以及**未接通电源时的放电功率**
- 系统托盘：显示主界面、退出；关闭窗口可最小化到托盘
- 开机自启动：使用计划任务以最高权限启动，避免每次登录弹 UAC
- 提供 Windows 安装程序（Inno Setup）
- 中英文界面，默认跟随 Windows 显示语言，也可在界面右上角切换
- 启动时自动请求管理员权限（WMI 热控接口需要）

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

运行 `tcc-g15-rs-0.1.0-setup.exe` 安装到 `Program Files\TCC-G15-Rust`，并创建开始菜单/桌面快捷方式。安装向导中的“开机自启动”选项会创建计划任务；卸载时会自动删除该任务。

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

需要 Rust 1.85+（edition 2024）。Windows 上可选：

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
  main.rs      启动、管理员权限、窗口/图标
  app.rs       egui 界面、托盘、G 键、温度保护、续航显示
  gkey.rs      Dell F9 / G 键全局热键
  backend.rs   后台 WMI 轮询线程与命令通道
  awcc.rs      AWCCWmiMethodFunction 热控/风扇接口
  battery.rs   标准 ACPI 电池 WMI + Dell DDV WMI + 续航估算
  hardware.rs  CPU / GPU 型号检测
  config.rs    配置读写
  i18n.rs      中英文文案
```

## 已知限制 / 未移植功能

- Windows Toast 通知暂未移植；保留了托盘提示和窗口标题显示。
- 托盘图标使用 48×48 绘制，但最终显示尺寸由 Windows 任务栏决定；CPU/GPU 温度在图标中，电池温度/放电功率在托盘提示和窗口标题中。
- 电池温度、电流等 DDV 字段需要管理员权限；非管理员运行时温度会显示 `--`，功率/电量仍可通过标准 WMI 读取。
- F9/G 键热键占用了虚拟键 `0x80`，与原 Python 版相同；如果旧版仍在运行，可能提示热键注册失败，退出旧版即可。
- 仅支持 Windows 10/11。

## 致谢

- 原项目：[AlexIII/tcc-g15](https://github.com/AlexIII/tcc-g15)，以及 `mingzun09/tcc-g15`
- Dell DDV WMI 字段参考 Linux `dell-wmi-ddv` 文档
- 界面使用 [egui / eframe](https://github.com/emilk/egui)

## License

GPL v3，见 [LICENSE](LICENSE)。
