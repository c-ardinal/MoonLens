<p align="center">
  <img src="docs/images/readme/icon.png" alt="" width="128" height="128"><br>
  <img src="docs/images/readme/logo.png" alt="MoonLens" width="429">
</p>

<p align="center">
  <b>Translate on-screen text, device audio and files, instantly and entirely on your device</b>
</p>

<p align="center">
  <a href="https://github.com/c-ardinal/MoonLens/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/c-ardinal/MoonLens?include_prereleases&style=for-the-badge&label=release&labelColor=1a140c&color=f2a93b"></a>
  <img alt="Windows | macOS | Linux" src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux-f2a93b?style=for-the-badge&labelColor=1a140c">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-f2a93b?style=for-the-badge&labelColor=1a140c"></a>
  <br>
  <img alt="Fully local" src="https://img.shields.io/badge/Fully%20local-nothing%20sent-f2a93b?style=for-the-badge&labelColor=1a140c">
  <img alt="Free" src="https://img.shields.io/badge/Price-free-f2a93b?style=for-the-badge&labelColor=1a140c">
  <img alt="CPU / GPU" src="https://img.shields.io/badge/CPU%20%2F%20GPU-both-f2a93b?style=for-the-badge&labelColor=1a140c">
</p>

<p align="center">
  <a href="README.md">日本語</a> ・ English
</p>

---

<!-- Promo video: the URL registered with GitHub's attachment upload goes here (plays inside the README) -->

<p align="center">
  <img src="docs/images/readme/home.en.png" alt="MoonLens home screen" width="800">
</p>

## Highlights

| | |
| --- | --- |
| 🔒 **Fully local** | Text recognition, translation and speech recognition all run on your device. No image, text or audio ever leaves it; the network is used only to download models |
| 🆓 **Free** | Every feature is free. No account needed |
| ⚡ **CPU and GPU** | Works on devices without a GPU, and runs faster with one (NVIDIA, AMD, Intel, Apple silicon) |
| ⌨️ **Always at hand** | Start any translation feature with a shortcut of your choice. Lives in the system tray |

## Features

### 🪟 Window translation

The heart of MoonLens. Place a translation window anywhere on screen: it keeps reading the text behind it and shows the translation where the original is.

- Open **any number of windows, at any size and position**. Translate a region by placing a window over it, the whole screen by maximizing one
- Follows changing text such as subtitles and chat
- Display: overlay (on the original), ruby (between lines), balloon, or a separate window
- Click-through mode (clicks go to the app behind) and operate mode (select and copy the translation)
- **Attach** a window to another app's window so it follows that window's moves and resizes
- Reads vertical text too
- Explains or summarizes the text on show
- Save and restore window arrangements as layout sets

### 🔊 Audio translation

Recognizes the audio of videos, streams and calls, and shows the translation as subtitles.

- Source: the whole device, a single app, or a microphone
- **Conversation**: detects the language of each utterance from the microphone and translates both ways
- **Read aloud**: speaks the translation with the OS speech synthesizer

### 📄 File translation

Picks the processing from the file type. Several files can be queued at once.

| Type | Processing |
| --- | --- |
| Image | Recognizes and translates the text |
| PDF | Translates page by page (skips text recognition for PDFs that carry text) |
| Video / audio | Recognizes and translates the speech and saves subtitles as SRT or text. Plays the file with synced subtitles. Can burn subtitles into the video (needs ffmpeg) |

### ✏️ Text translation

Translates typed text instantly, with glossary and context support. Hover a phrase to highlight its counterpart in the original or translation.

Glossaries apply to every feature; app-specific glossaries can be added too.

<table>
  <tr>
    <td width="50%"><img src="docs/images/readme/file-image.en.png" alt="File translation (image)"></td>
    <td width="50%"><img src="docs/images/readme/text.en.png" alt="Text translation"></td>
  </tr>
  <tr>
    <td align="center">File translation (image)</td>
    <td align="center">Text translation</td>
  </tr>
</table>

## Support by OS

✅ supported　⚠️ with conditions　— not supported

| Feature | Windows | macOS | Linux |
| --- | :---: | :---: | :---: |
| Window translation | ✅ | ✅ | ✅ |
| Window translation: read app text directly (skips text recognition) | ✅ | — | — |
| Window translation: attach to another app's window | ✅ | ✅ | ⚠️ X11 only |
| Window translation: streaming window (attached window + translations) | ✅ | — | — |
| Audio translation: whole-device audio | ✅ | ⚠️ needs a virtual audio device | ✅ |
| Audio translation: per-app audio | ✅ | — | — |
| Audio translation: microphone and conversation | ✅ | ✅ | ✅ |
| Read aloud | ✅ | ✅ | ⚠️ needs speech-dispatcher |
| File translation (image, PDF, video, audio) | ✅ | ✅ | ✅ |
| Subtitle burn-in | ⚠️ needs ffmpeg | ⚠️ needs ffmpeg | ⚠️ needs ffmpeg |
| Text translation and history | ✅ | ✅ | ✅ |
| GPU translation | ✅ Vulkan | ✅ Metal | ✅ Vulkan |
| GPU text recognition | ✅ DirectML | — | — |
| Extra triggers (mouse buttons, double tap, gamepad) | ✅ | — | — |

- On macOS, whole-device audio needs a virtual audio device such as BlackHole.
- On Linux under Wayland, attaching windows and similar features need X11 (XWayland).

## Install

Download the file for your OS from [Releases](https://github.com/c-ardinal/MoonLens/releases).

| OS | File | Notes |
| --- | --- | --- |
| Windows 10 / 11 (x64) | `MoonLens_<version>_x64-portable.zip` | No installer. Extract anywhere and run `MoonLens.exe`. Unsigned, so SmartScreen appears ("More info → Run anyway"). Needs the WebView2 runtime (built into Windows 11; you are told at start-up if it is missing) |
| macOS 11 or later (Apple silicon) | `MoonLens_<version>_aarch64.dmg` | Unsigned. On first launch use "System Settings → Privacy & Security → Open Anyway". Needs screen recording, microphone and accessibility permissions |
| Linux (x64) | `.AppImage` / `.deb` / `.rpm` | Make the AppImage executable with `chmod +x`. On Wayland the screen is captured through the portal |

### First launch

1. The home screen opens (MoonLens also stays in the system tray; with `--hidden` it starts in the tray only).
2. Setup picks models that suit your device and downloads them. The default translation model is PLaMo 3 Translate 2B (about 1.8 GB). Downloads can be paused and resumed.
3. Press `Ctrl+Shift+Space` (`⌘⇧Space` on macOS) to open a window-translation window at the mouse pointer. Move and resize it over what you want translated.

### Main shortcuts

Changeable in Settings. On macOS `Ctrl` is `⌘`.

| Action | Keys |
| --- | --- |
| Window translation (add a window) | `Ctrl+Shift+Space` |
| Window translation: show / close all | `Ctrl+Shift+P` |
| Window translation: click-through / operate (all windows) | `Ctrl+Shift+E` |
| Window translation: pause / resume (all windows) | `Ctrl+Shift+X` |
| Window translation: show original (while held) | `Ctrl+Shift+O` |
| Audio translation | `Ctrl+Shift+S` |
| Audio translation: click-through / operate (all windows) | `Ctrl+Shift+Y` |
| Auto-hide title bars | `Ctrl+Shift+F` |
| History | `Ctrl+Shift+H` |
| Command palette | `Ctrl+K` |

### Update

Windows: quit the app and replace the extracted folder with the new one. Settings, history and models are stored elsewhere and stay.
If an older installer version (setup.exe / .msi) is installed, uninstall it first (leave "delete app data" unchecked) and move to the zip.

### Uninstall

Windows: quit the app and delete the extracted folder (no registry entries). Linux / macOS: remove it the usual way for your OS.
The following folders remain on every OS; delete them by hand if no longer needed. Settings → Data shows their actual paths and sizes
(details in [docs/lifecycle.md](docs/lifecycle.md)).

- Windows: `%APPDATA%\io.moonlens.app\`, `%LOCALAPPDATA%\io.moonlens.app\`
- macOS: `~/Library/Application Support/io.moonlens.app/`
- Linux: `~/.config/io.moonlens.app/`, `~/.local/share/io.moonlens.app/`

## Models

| Use | Model | Notes |
| --- | --- | --- |
| Translation (default) | PLaMo 3 Translate 2B | Also 0.8B (less memory) and 8B (higher quality) |
| Translation (business use) | Hy-MT3 1.8B | Business use without registration |
| Explain / summarize | Gemma 4 E4B | |
| Text recognition | PP-OCRv6 small | Optional models for Korean, Cyrillic and more |
| Speech recognition | Whisper large-v3-turbo | small also available |

Business use of PLaMo requires prior registration with its developer ([PLaMo Community License](https://plamo.preferredai.jp/info/plamo-community-license-en)).

## License

MoonLens itself is under the [MIT License](LICENSE).

Full license texts of bundled libraries (Rust crates, npm packages, llama.cpp) ship with every release as
`THIRD_PARTY_LICENSES.html` and are attached to Releases.
The bundled DotGothic16 font is under the SIL Open Font License 1.1 (`static/fonts/DotGothic16-OFL.txt`).

Models downloaded by the app follow their own licenses.

| Model | License |
| --- | --- |
| PLaMo 3 Translate 2B / 0.8B / 8B | [PLaMo Community License](https://plamo.preferredai.jp/info/plamo-community-license-en) |
| Hy-MT3 1.8B | [Apache-2.0](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/blob/main/LICENSE.txt) |
| Gemma 4 E4B / E2B | [Apache-2.0](https://ai.google.dev/gemma/apache_2) |
| PP-OCRv6 small, PP-OCRv5 mobile (extra scripts) | [Apache-2.0](https://github.com/PaddlePaddle/PaddleOCR/blob/main/LICENSE) |

For fast text recognition the app downloads the official ONNX Runtime build ([MIT](https://github.com/microsoft/onnxruntime/blob/main/LICENSE); the Windows build includes [DirectML](https://github.com/microsoft/DirectML/blob/master/LICENSE)).

## For developers

Architecture, configuration and build steps: [docs/development.md](docs/development.md) (Japanese).

---

<p align="center">Built with PLaMo.</p>
