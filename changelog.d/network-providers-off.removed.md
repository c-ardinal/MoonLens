- The DeepL, Gemini and Ollama translators are removed. They were off by
  default and could only be turned on by editing `config.toml`; now no
  setting can make MoonLens send text to another service. Leftover entries
  for them in `config.toml` are ignored and offered for removal.
