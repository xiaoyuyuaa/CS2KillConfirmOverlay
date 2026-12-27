# KillConfirmGameBar 中文说明

KillConfirmGameBar 是一个用于 Counter-Strike 2 的击杀确认 Xbox Game Bar 悬浮窗。它通过 CS2 Game State Integration（GSI）接收游戏状态，播放击杀语音、显示击杀动画，并支持自定义枪声替换和自定义切枪声音。游戏中可按 `Win + G` 打开 Xbox Game Bar。

本仓库从 [eachkinji/CS2KillConfirmOverlay](https://github.com/eachkinji/CS2KillConfirmOverlay) Fork 而来，当前源码版本为 3.5.1.0。

本项目使用了 AI 生成的代码。

[English](README.md) | [简体中文](README.zh-CN.md)

## 功能

- CS2 击杀确认音效和击杀图标。
- Xbox Game Bar 悬浮窗。
- 支持普通击杀、爆头、刀杀、首杀、最后一杀等动画效果。
- 可以在控制面板里切换语音包。
- **枪声替换**：按武器使用自定义枪声，开火时短暂压低 CS2 原声音量后播放替换音效。
- **自定义切枪声音**：当前手持武器发生变化时播放自定义音效。
- 支持小范围分发用的 Windows 安装包。

当前语音包：

- `swat GR / swat BL`
- `tiger GR / tiger BL`
- `cfsex`
- `women GR / women BL`

## 音频自定义

枪声替换和切枪音效都在**控制面板**中配置，默认关闭。两项功能都只使用 GSI 和 Windows 正常音频接口，不修改游戏文件，也不向游戏进程注入代码。

### 枪声替换

- 在 `cs2.exe` 处于前台、本地玩家存活且手持受支持武器时，按下鼠标左键立即播放对应枪声，不再等待 GSI 的 `ammo_clip` 减少；全自动武器按住左键时会按射速连续播放。
- 开火时短暂压低 `cs2.exe` 音频会话的音量，再播放选定的替换枪声。
- 覆盖 35 把武器：手枪、冲锋枪、步枪、狙击枪、霰弹枪、机枪和宙斯 x27。
- 支持总开关、原声保留比例、音量恢复时间、逐武器风格选择和试听。
- 全自动扫射会保留部分原声作为节奏骨架。
- 枪声之间不会互相打断：每条枪声都可以完整播放，多条枪声可以同时播放。切枪声音会强制打断当前所有正在播放的枪声以及上一条切枪声，然后播放最新的切枪声音。
- 当前手持武器仍然来自 GSI，武器识别跟随游戏上报的当前武器。

素材目录：

```text
%LOCALAPPDATA%\Packages\KillConfirmGameBar.Overlay_5jgcw66eyez0m\LocalState\GunSounds\<武器>\<风格>\
```

示例：

```text
GunSounds\ak47\my-ak\1.wav
GunSounds\ak47\my-ak\2.wav
```

支持 WAV、MP3、OGG、M4A。同一风格目录最多读取 5 个文件并轮流播放。控制面板中的“枪声替换”卡片可以查看可用风格和武器列表、打开素材目录、刷新素材以及试听。

### 自定义切枪声音

- 通过 GSI 检测当前手持武器变化。
- 武器变化时播放新武器对应的自定义音效。
- 换弹、服务启动后的首个样本、回合切换、死亡、观战和复活不会误触发切枪音效。
- 同一时间选择一个全局风格，对所有武器生效；控制面板提供试听武器选择和试听按钮。
- 切换左右手持枪时同样播放当前武器的切枪音效。CS2 GSI 不提供左右手状态，因此服务会在 `cs2.exe` 处于前台且本地玩家存活时监听配置的切换左右手按键。点击控制面板里的按键按钮后，直接按下任意键盘按键或鼠标侧键即可自动记录（默认 `H`，按 `Esc` 取消，15 秒未按键会自动退出捕获）。
- 支持从玩家 cfg 自动识别换手按键。点击“选择 cfg 并识别”可以手动选择 `.cfg` 文件，点击“自动识别 CS2 cfg”会扫描 CS2 的 cfg 目录。解析器支持 `switchhands`、`toggle cl_righthand`、`cl_righthand`、`bindtoggle ... cl_righthand` 以及指向这些命令的别名；识别到的所有按键都会录入。手动按键捕获入口仍然保留，手动捕获会覆盖自动识别的多键列表。

素材目录：

```text
%LOCALAPPDATA%\Packages\KillConfirmGameBar.Overlay_5jgcw66eyez0m\LocalState\SwitchSounds\<风格>\
```

按武器代号命名文件：

```text
SwitchSounds\default\ak47.wav
SwitchSounds\default\awp.wav
SwitchSounds\default\knife.wav
SwitchSounds\default\common.wav
```

支持 WAV、MP3、OGG、M4A。没有精确匹配文件时会使用 `common`。`knife_t` 会回退到 `knife`，`usp_silencer` 回退到 `usp`，`m4a1_silencer` 回退到 `m4a1`。也接受带 `weapon_` 前缀的文件名，例如 `weapon_ak47.wav`。

切枪音效是**叠加播放**的，不会压低或替换游戏原始的切枪声。

### 音频素材

本仓库和安装包不内置任何自定义枪声或切枪音频素材，请只使用你有权使用的音频文件。

## 使用要求

- Windows 10/11
- 已启用 Xbox Game Bar
- Counter-Strike 2

如果你要从源码构建，还需要：

- Rust 工具链
- Visual Studio 或 Visual Studio Build Tools，并安装 Windows/UWP/MSIX 相关工具
- Inno Setup 6，仅在需要构建 `.exe` 安装器时使用

## 安装

普通用户请运行 release 包中的安装器。

安装后：

1. 按 `Win + G` 打开 Xbox Game Bar。
2. 打开 Kill Confirm Overlay 小组件。
3. 启动 CS2。
4. 安装器会尝试自动配置 CS2 Game State Integration。

这个项目会使用一个本地 companion service。安装器会安装应用包，并设置 Xbox Game Bar 小组件需要的本地连接。

## CS2 Game State Integration

CS2 需要一个 GSI 配置，地址指向：

```text
http://127.0.0.1:10087/
```

安装器会尝试自动创建这个配置。如果击杀或自定义音效没有触发，可以手动把 `KillConfirmService/gsi/gamestate_integration_killconfirm.cfg` 放到 CS2 的 cfg 目录：

```text
C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\cfg\
```

上游参考 GSI 配置：

```text
https://github.com/st0nie/gsi-cs2-rs/blob/main/gsi_cfg/gamestate_integration_fast.cfg
```

## 注意事项

- 插件会监听本地端口来接收 CS2 Game State Integration 事件。开启系统代理可能导致本地服务收不到事件，表现为组件已启动，但击杀或自定义音效没有反应。使用 Clash 等代理工具时，游玩前建议关闭系统代理。
- 枪声替换需要控制 `cs2.exe` 的 Windows 音频会话。如果会话控制失败，替换枪声仍可播放，但无法压低原声。
- 仓库和安装包不内置自定义枪声与切枪音效，需要自行放入上述目录。

## 从源码构建

在仓库根目录运行：

```powershell
.\Build-IntegratedPackage.ps1
```

创建可转移安装包：

```powershell
.\Build-TransferPackage.ps1
```

创建可选的安装器：

```powershell
.\Build-Installer.ps1
```

`Build-TransferPackage.ps1` 和 `Build-Installer.ps1` 还要求仓库根目录同级存在 `Vclibs` 文件夹，里面包含离线依赖 `vclibs.appx`、`vclibs2.appx` 和 `gamebar.AppxBundle`。

## 项目结构

- `KillConfirmService`：Rust 本地服务，负责接收 CS2 GSI、播放音频、控制音频会话以及枪声/切枪音效模块。
- `Widget`：Xbox Game Bar 小组件和设置窗口。
- `Package`：Windows 打包项目。
- `Installer`：安装器相关文件。
- `SourceAssets`：源动画、音频、图标和语音包。

构建时会从 `SourceAssets` 刷新生成最终打包用的资源文件。

## 说明

- 应用只和本机 `127.0.0.1` 上的本地服务通信。
- 每个语音包里的 `sound.lua` 控制语音播放逻辑。
- 请只安装来自可信来源的语音包和自定义音频。
- 测试签名文件只用于开发构建。正式发布建议使用正式证书或可信签名服务。
- 枪声替换和切枪音效使用 GSI、Windows 全局按键状态（`GetAsyncKeyState`）和 Windows 正常音频 API。cfg 导入只读取所选 cfg 文件或 CS2 的 cfg 目录。不读写 CS2 内存、不打补丁、不修改游戏文件，也不注入游戏进程。

## 致谢

Rust 服务基于 st0nie 的开源项目 `cskillconfirm`：

```text
https://github.com/st0nie/cskillconfirm
```

本项目也使用了 `gsi-cs2-rs`：

```text
https://github.com/st0nie/gsi-cs2-rs
```

枪声配置档案和音频会话压低方案参考并改编自 gufan0000 的 `cs2-customizer`（GPL-3.0-or-later）：

```text
https://github.com/gufan0000/cs2-customizer
```

此外，本项目还使用了以下作品的资源或灵感：

**gd656killicon**，作者 MinecraftGD656：

```text
https://github.com/MinecraftGD656/gd656killicon
```

**Steam 创意工坊条目（ID: 2721562982）**：

```text
https://steamcommunity.com/sharedfiles/filedetails/?id=2721562982
```

上游项目：

```text
https://github.com/eachkinji/CS2KillConfirmOverlay
```

## 许可证

本项目使用 GNU Affero General Public License v3.0。详见 `LICENSE`。

本项目与 Valve、Microsoft、Xbox、CrossFire、Valorant、Battlefield 或其他游戏发行商无官方关联。
