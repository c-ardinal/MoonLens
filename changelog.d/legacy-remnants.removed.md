- Speech recognition through an external whisper.cpp server is removed;
  live subtitles use the built-in engine only.
- PP-OCRv5 as the main text recognition model is removed; PP-OCRv6 is
  required (PP-OCRv5 mobile stays as the optional model for extra scripts).
- Settings that no feature read are removed from `config.toml`, such as
  overlay blur and saturation, interface font families, capture-window
  shortcut, at-rest encryption, per-request cost limits and parallel
  provider racing.
- Upgrades of `config.toml` files written by pre-release builds are
  removed; outdated keys there are ignored and offered for removal.
- Reverse image search (opening a web search for a captured image) is
  removed, with its shortcut and provider chain.
- The cloud and network permission settings (`privacy.allow_cloud_globally`,
  `allow_cloud` and `allow_network` of each provider chain) are removed: a
  provider that sends data off the device never runs.
