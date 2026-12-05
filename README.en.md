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
  <br>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-f2a93b?style=for-the-badge&labelColor=1a140c"></a>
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

|                    |                                                                                                                                                              |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Fully local**    | Text recognition, speech recognition and translation all run on your device. No image, text or audio leaves it; the network is used only to download models. |
| **Free**           | Every feature is free. No account needed.                                                                                                                    |
| **CPU and GPU**    | Runs on the CPU, faster with a GPU.                                                                                                                          |
| **Always at hand** | Start any translation feature with a shortcut of your choice. Lives in the system tray.                                                                      |

## Features

### Window translation

Place a translation window anywhere on screen: it keeps reading the text behind it and shows the translation where the original is.

- Open any number of windows, at any size and position. Translate a region by placing a window over it, the whole screen by maximizing one.
- Follows changing text such as subtitles and chat.
- Choose overlay, ruby, balloon or a separate window.
- Click-through mode (clicks go to the app behind) and operate mode (select and copy the translation).
- Attach a window to another app's window so it follows that window's moves and resizes.
- Reads vertical text too.
- Explains or summarizes the text on show.
- Save and restore window arrangements as layout sets.

### Audio translation

Recognizes the audio of videos, streams and calls, and shows the translation as subtitles.

- Translate the whole device or a single app.
- Conversation mode detects the language of each utterance from the microphone and translates both ways.
- Reads the translation aloud with the OS speech synthesizer.

### File translation

Picks the processing from the file type. Several files can be queued at once.

| Type          | Processing                                                                                                                                              |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Image         | Recognizes and translates the text.                                                                                                                     |
| PDF           | Translates page by page (skips text recognition for PDFs that carry text).                                                                              |
| Video / audio | Recognizes and translates the speech and saves subtitles as SRT or text. Plays the file with synced subtitles and can burn subtitles in (needs ffmpeg). |

<img src="docs/images/readme/file-image.en.png" alt="File translation (image)">

### Text translation

Translates typed text instantly, with glossary and context support.
Hover a phrase to highlight its counterpart in the original or translation.
Glossaries apply to every feature; app-specific glossaries can be added too.

<img src="docs/images/readme/text.en.png" alt="Text translation">

## Support by OS

✅ supported　⚠️ with conditions　— not supported

| Area               | Feature                                              | Windows         |              macOS              |           Linux            |
| :----------------- | ---------------------------------------------------- | --------------- | :-----------------------------: | :------------------------: |
| Window translation | Translation by text recognition                      | ✅              |               ✅                |             ✅             |
| Window translation | Faster reading of on-screen UI text                  | ✅              |                —                |             —              |
| Window translation | Attach to app windows                                | ✅              |               ✅                |        ⚠️ X11 only         |
| Window translation | Streaming window (attached window + translations)    | ✅              |                —                |             —              |
| Window translation | Multiple windows at once                             | ✅              |               ✅                |             ✅             |
| Window translation | Display styles (overlay, ruby, balloon, separate)    | ✅              |               ✅                |             ✅             |
| Window translation | Click-through and operate modes                      | ✅              |               ✅                |             ✅             |
| Window translation | Pin position, auto-hide title bar                    | ✅              |               ✅                |             ✅             |
| Window translation | Explain / summarize                                  | ✅              |               ✅                |             ✅             |
| Window translation | Layout sets (auto-restore per app)                   | ✅              |               ✅                |        ⚠️ X11 only         |
| Window translation | Hidden from screenshots and recordings               | ✅ switchable   |        ⚠️ always hidden         |             —              |
| Audio translation  | Whole-device audio                                   | ✅              | ⚠️ needs a virtual audio device |             ✅             |
| Audio translation  | Per-app audio                                        | ✅              |                —                |             —              |
| Audio translation  | Conversation mode                                    | ✅              |               ✅                |             ✅             |
| Audio translation  | SRT export of translation history                    | ✅              |               ✅                |             ✅             |
| File translation   | Image, PDF, video and audio                          | ✅              |               ✅                |             ✅             |
| File translation   | Subtitle burn-in                                     | ⚠️ needs ffmpeg |         ⚠️ needs ffmpeg         |      ⚠️ needs ffmpeg       |
| File translation   | Video playback with subtitles                        | ✅              |               ✅                |             ✅             |
| Text translation   | Text translation                                     | ✅              |               ✅                |             ✅             |
| Common             | History                                              | ✅              |               ✅                |             ✅             |
| Common             | GPU translation                                      | ✅ Vulkan       |            ✅ Metal             |         ✅ Vulkan          |
| Common             | GPU text recognition                                 | ✅ DirectML     |                —                |             —              |
| Common             | Extra triggers (mouse buttons, double tap, gamepad)  | ✅              |                —                |             —              |
| Common             | Glossary                                             | ✅              |               ✅                |             ✅             |
| Common             | Per-app glossary (switches with the attached app)    | ✅              |               ✅                |        ⚠️ X11 only         |
| Common             | Global shortcuts                                     | ✅              |               ✅                |        ⚠️ X11 only         |
| Common             | Start at login, system tray                          | ✅              |               ✅                |             ✅             |
| Common             | Display language (Japanese, English)                 | ✅              |               ✅                |             ✅             |
| Common             | Phrase highlighting between original and translation | ✅              |               ✅                |             ✅             |
| Common             | Read aloud                                           | ✅              |               ✅                | ⚠️ needs speech-dispatcher |

- On macOS, whole-device audio needs a virtual audio device such as BlackHole.
- On Linux under Wayland, attaching windows and similar features need X11 (XWayland).

## Install

Download the file for your OS from [Releases](https://github.com/c-ardinal/MoonLens/releases).

| OS                                | File                                                      | Notes                                                                                                                                                                                                             |
| --------------------------------- | --------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows 10 / 11 (x64)             | `MoonLens_<version>_windows_x64.zip`                      | No installer. Extract anywhere and run `MoonLens.exe`. Unsigned, so SmartScreen appears ("More info → Run anyway"). Needs the WebView2 runtime (built into Windows 11; you are told at start-up if it is missing) |
| macOS 14 or later (Apple silicon) | `MoonLens_<version>_apple-mac_arm64.dmg`                  | Unsigned. On first launch use "System Settings → Privacy & Security → Open Anyway". Needs screen recording, microphone and accessibility permissions                                                              |
| Linux (x64)                       | `MoonLens_<version>_linux_x64.AppImage` / `.deb` / `.rpm` | Make the AppImage executable with `chmod +x`. On Wayland the screen is captured through the portal                                                                                                                |

### First launch

1. The home screen opens (MoonLens also stays in the system tray; with `--hidden` it starts in the tray only).
2. Setup picks models that suit your device and downloads them. The default translation model is PLaMo 3 Translate 2B (about 1.8 GB). Downloads can be paused and resumed.
3. Press `Ctrl+Shift+Space` (`⌘⇧Space` on macOS) to open a window-translation window at the mouse pointer. Move and resize it over what you want translated.

### Main shortcuts

Changeable in Settings. On macOS `Ctrl` is `⌘`.

| Action                                                    | Keys               |
| --------------------------------------------------------- | ------------------ |
| Window translation (add a window)                         | `Ctrl+Shift+Space` |
| Window translation: show / close all                      | `Ctrl+Shift+P`     |
| Window translation: click-through / operate (all windows) | `Ctrl+Shift+E`     |
| Window translation: pause / resume (all windows)          | `Ctrl+Shift+X`     |
| Window translation: show original (while held)            | `Ctrl+Shift+O`     |
| Audio translation                                         | `Ctrl+Shift+S`     |
| Audio translation: click-through / operate (all windows)  | `Ctrl+Shift+Y`     |
| Auto-hide title bars                                      | `Ctrl+Shift+F`     |
| History                                                   | `Ctrl+Shift+H`     |
| Command palette                                           | `Ctrl+K`           |

### Update

Windows: quit the app and replace the extracted folder with the new version. Settings, history and models are stored elsewhere.

### Uninstall

Windows: quit the app and delete the extracted folder (no registry entries). Linux / macOS: remove it the usual way for your OS.
The following folders remain on every OS; delete them by hand if no longer needed. Settings → Data shows their actual paths and sizes
(details in [docs/lifecycle.md](docs/lifecycle.md)).

- Windows: `%APPDATA%\io.moonlens.app\`, `%LOCALAPPDATA%\io.moonlens.app\`
- macOS: `~/Library/Application Support/io.moonlens.app/`
- Linux: `~/.config/io.moonlens.app/`, `~/.local/share/io.moonlens.app/`

## Models

| Use                   | Model             | Notes                                                                      |
| --------------------- | ----------------- | -------------------------------------------------------------------------- |
| Translation (default) | PLaMo 3 Translate | 0.8B, 2B or 8B                                                             |
| Translation           | Hy-MT3 1.8B       | Business use without registration                                          |
| Translation           | Gemma 4           | E2B or E4B                                                                 |
| Explain / summarize   | Gemma 4           | E2B or E4B                                                                 |
| Text recognition      | PP-OCRv6 small    | -                                                                          |
| Text recognition      | PP-OCRv5 mobile   | Optional models for scripts v6 does not cover, such as Korean and Cyrillic |
| Speech recognition    | Whisper           | large-v3-turbo or small                                                    |

Business use of PLaMo may require prior registration with its developer.
Read the [PLaMo Community License](https://plamo.preferredai.jp/info/plamo-community-license-en) before use.

## License

MoonLens itself is under the [MIT License](LICENSE).

Full license texts of bundled libraries and models (Rust crates, npm packages, llama.cpp, whisper.cpp, Silero VAD for voice activity detection) ship with every release as
`THIRD_PARTY_LICENSES.html`.
The bundled DotGothic16 font is under the SIL Open Font License 1.1 (`static/fonts/DotGothic16-OFL.txt`).

Models downloaded by the app follow their own licenses.

| Model                            | License                                                                                 |
| -------------------------------- | --------------------------------------------------------------------------------------- |
| PLaMo 3 Translate 2B / 0.8B / 8B | [PLaMo Community License](https://plamo.preferredai.jp/info/plamo-community-license-en) |
| Hy-MT3 1.8B                      | [Apache-2.0](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/blob/main/LICENSE.txt)     |
| Gemma 4 E4B / E2B                | [Apache-2.0](https://ai.google.dev/gemma/apache_2)                                      |
| PP-OCRv6 small, PP-OCRv5 mobile  | [Apache-2.0](https://github.com/PaddlePaddle/PaddleOCR/blob/main/LICENSE)               |

For fast text recognition the app downloads the official ONNX Runtime build ([MIT](https://github.com/microsoft/onnxruntime/blob/main/LICENSE); the Windows build includes [DirectML](https://github.com/microsoft/DirectML/blob/master/LICENSE)).

## For developers

Architecture, configuration and build steps: [docs/development.md](docs/development.md) (Japanese).

---

<p align="center">Built with PLaMo.</p>
