# KillConfirmGameBar

KillConfirmGameBar is a Counter-Strike 2 kill-confirm overlay for Xbox Game Bar. It plays voice lines, shows animated kill effects, replaces gunshot sounds, and can play custom weapon-switch sounds using CS2 Game State Integration (GSI).

This fork is based on [eachkinji/CS2KillConfirmOverlay](https://github.com/eachkinji/CS2KillConfirmOverlay) and is maintained at [xiaoyuyuaa/CS2KillConfirmOverlay](https://github.com/xiaoyuyuaa/CS2KillConfirmOverlay). The current source version in this fork is 3.5.1.0.

This project incorporates AI-generated code.

[English](README.md) | [简体中文](README.zh-CN.md)

## Features

- CS2 kill-confirm sound effects and animated kill icons.
- Xbox Game Bar overlay widget.
- Animated effects for normal kills, headshots, knife kills, first kills, and last kills.
- Voice-pack switching from the control panel.
- **Gunshot replacement:** replace your own shots with custom per-weapon samples while briefly lowering the CS2 audio session.
- **Custom weapon-switch sounds:** play your own sound whenever the held weapon changes.
- Small-group Windows installer support.

Current voice packs:

- `swat GR / swat BL`
- `tiger GR / tiger BL`
- `cfsex`
- `women GR / women BL`

## Audio Customization

Both audio features are configured from the **Control Panel** (`Kill Confirm Overlay` settings window). They are disabled by default and do not modify game files or inject code into the CS2 process.

### Gunshot replacement

- Detects shots from your left mouse button while `cs2.exe` is in the foreground, the local player is alive, and a supported weapon is being held. It no longer waits for the GSI `ammo_clip` drop, so playback starts immediately; automatic weapons repeat while the button is held at their fire rate.
- Briefly lowers the `cs2.exe` audio session's volume and plays the selected replacement sample through the local service.
- Covers 35 weapons: pistols, SMGs, rifles, sniper rifles, shotguns, machine guns, and the Zeus x27.
- Supports a master switch, an original-sound ratio, a volume-recovery time, per-weapon style selection, and preview playback.
- Full-auto bursts keep part of the original shot as a rhythm layer, matching the behavior of the reference implementation.
- Gunshot replacement samples do not cut each other off: each shot can finish and overlapping shots play together. A switch sound forcibly interrupts all currently playing gunshots and the previous switch sound, then plays the latest switch sample.
- The held weapon still comes from GSI, so weapon recognition follows the game's reported active weapon.

Put audio files here:

```text
%LOCALAPPDATA%\Packages\KillConfirmGameBar.Overlay_5jgcw66eyez0m\LocalState\GunSounds\<weapon>\<style>\
```

Example:

```text
GunSounds\ak47\my-ak\1.wav
GunSounds\ak47\my-ak\2.wav
```

Supported formats are WAV, MP3, OGG, and M4A. Up to five files in a style folder are rotated as variants. The Control Panel's **Gunshot replacement** card lists available styles and weapon profiles, opens the folder, refreshes assets, and lets you preview a weapon.

### Custom weapon-switch sounds

- Detects a change of the currently held weapon from GSI.
- Plays the sound for the new weapon when a switch happens.
- Reloading, the first sample after startup, round changes, death, spectator mode, and respawn do not trigger a switch sound.
- One selected style applies to all weapons; the Control Panel provides a preview-target selector and preview button.
- Switching the viewmodel between left and right hands also plays the current weapon's switch sound. CS2 GSI does not expose the hand state, so the service listens for the configured hand-switch keys while `cs2.exe` is in the foreground and the local player is alive. Click the key button in the Control Panel and press any keyboard key or mouse side button to record it automatically (default `H`; `Esc` cancels capture, and capture times out after 15 seconds).
- The hand-switch key can be imported from a player cfg. Use **Select cfg and detect** to choose a `.cfg` file, or **Auto detect CS2 cfg** to scan the CS2 cfg folder. The parser recognizes `switchhands`, `toggle cl_righthand`, `cl_righthand`, `bindtoggle ... cl_righthand`, and aliases that lead to them, and records every matched key. Manual key capture remains available and overrides the imported key list.

Put audio files here:

```text
%LOCALAPPDATA%\Packages\KillConfirmGameBar.Overlay_5jgcw66eyez0m\LocalState\SwitchSounds\<style>\
```

Name files after the weapon ID:

```text
SwitchSounds\default\ak47.wav
SwitchSounds\default\awp.wav
SwitchSounds\default\knife.wav
SwitchSounds\default\common.wav
```

Supported formats are WAV, MP3, OGG, and M4A. `common` is used when no exact file exists. `knife_t` falls back to `knife`, `usp_silencer` to `usp`, and `m4a1_silencer` to `m4a1`. File names with the `weapon_` prefix (for example `weapon_ak47.wav`) are also accepted.

Switch sounds are **added on top of** the original in-game switch sound; this feature does not lower the CS2 audio session or replace the game's original sound.

### Audio assets

No custom gunshot or weapon-switch audio samples are bundled with this repository or the installer. Use only audio files you have the right to use.

## Requirements

- Windows 10/11
- Xbox Game Bar enabled
- Counter-Strike 2

If you want to build from source, you also need:

- Rust toolchain
- Visual Studio or Visual Studio Build Tools with Windows/UWP/MSIX tooling
- Inno Setup 6, only for building the optional `.exe` installer

## Install

For normal use, run the installer included with the release package.

After installing:

1. Open Xbox Game Bar with `Win + G`.
2. Open the Kill Confirm Overlay widget.
3. Start CS2.
4. The installer will try to configure CS2 Game State Integration automatically.

The overlay uses a small local companion service. The installer sets up the package and the local connection needed by the Xbox Game Bar widget.

## CS2 Game State Integration

CS2 needs a GSI config that points to:

```text
http://127.0.0.1:10087/
```

The installer tries to create this config automatically. If kill events do not trigger, place `KillConfirmService/gsi/gamestate_integration_killconfirm.cfg` in the CS2 cfg folder manually:

```text
C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\cfg\
```

The upstream GSI reference config is available here:

```text
https://github.com/st0nie/gsi-cs2-rs/blob/main/gsi_cfg/gamestate_integration_fast.cfg
```

## Important Notes

- The overlay listens on a local port for CS2 Game State Integration events. System-wide proxy tools can prevent the local service from receiving events. If the widget starts but kills or custom sounds do not trigger, turn off the system proxy before playing.
- This is especially relevant for proxy clients such as Clash-style tools.
- Gunshot replacement needs access to the Windows audio session of `cs2.exe`. If the session cannot be controlled, replacement sounds can still play, but the original gunshots will not be lowered.
- Custom gunshot and switch sounds are not bundled. Add your own files under the directories described above.

## Build From Source

From the repository root:

```powershell
.\Build-IntegratedPackage.ps1
```

To create a transferable install package:

```powershell
.\Build-TransferPackage.ps1
```

To create the optional installer:

```powershell
.\Build-Installer.ps1
```

`Build-TransferPackage.ps1` and `Build-Installer.ps1` also expect a `Vclibs` folder next to the repository root containing the offline prerequisites `vclibs.appx`, `vclibs2.appx`, and `gamebar.AppxBundle`.

## Project Layout

- `KillConfirmService`: Rust local service for CS2 Game State Integration, audio playback, session ducking, and the gunshot/switch-sound modules.
- `Widget`: Xbox Game Bar widget and the settings window.
- `Package`: Windows packaging project.
- `Installer`: installer wrapper files.
- `SourceAssets`: source animations, audio, icons, and voice packs.

Generated package-ready files are refreshed from `SourceAssets` during the build.

## Notes

- The app communicates only with a local service on `127.0.0.1`.
- Voice-pack behavior is controlled by `sound.lua` files inside each sound pack.
- Only install sound packs and custom audio from sources you trust.
- Test signing files are for development builds only. Public releases should be signed with a proper release certificate or trusted signing service.
- Gunshot replacement and switch sounds use GSI, Windows global input state (`GetAsyncKeyState`), and normal Windows audio APIs. CFG import reads only the selected cfg file or CS2's cfg folder. The app does not read or write CS2 memory, patch game files, or inject into the game process.

## Credits

The Rust service is based on the open-source `cskillconfirm` project by st0nie:

```text
https://github.com/st0nie/cskillconfirm
```

This project also uses `gsi-cs2-rs`:

```text
https://github.com/st0nie/gsi-cs2-rs
```

Gunshot profiles and session-ducking concepts are adapted from `cs2-customizer` by gufan0000 (GPL-3.0-or-later):

```text
https://github.com/gufan0000/cs2-customizer
```

Additionally, this project incorporates resources and inspiration from the following works:

**gd656killicon** by MinecraftGD656:

```text
https://github.com/MinecraftGD656/gd656killicon
```

**Steam Workshop Item (ID: 2721562982)**:

```text
https://steamcommunity.com/sharedfiles/filedetails/?id=2721562982
```

Upstream project:

```text
https://github.com/eachkinji/CS2KillConfirmOverlay
```

## License

This project is licensed under the GNU Affero General Public License v3.0. See `LICENSE`.

This project is not affiliated with Valve, Microsoft, Xbox, CrossFire, Valorant, Battlefield, or any other game publisher.
