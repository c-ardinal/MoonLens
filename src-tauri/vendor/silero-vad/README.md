# Silero VAD (vendored model)

`ggml-silero-v6.2.0.bin`: Silero VAD v6.2.0 converted to the ggml format that
whisper.cpp's built-in voice activity detection reads.

- Model: https://github.com/snakers4/silero-vad (MIT License, see `LICENSE`)
- ggml conversion: https://huggingface.co/ggml-org/whisper-vad
  (`ggml-silero-v6.2.0.bin`, MIT)

The file is compiled into the app (`include_bytes!` in
`src/providers/asr_local.rs`) and written next to the Whisper models on first
use, so no download is needed.
