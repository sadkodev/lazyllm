# Configuration Guide

LazyLLM uses TOML configuration files for customization. This guide explains the available configuration options.

## Configuration File Location

By default, LazyLLM looks for its configuration file in:
- `~/.config/lazyllm/config.toml` (Linux/macOS)
- `%APPDATA%\lazyllm\config.toml` (Windows)

You can override this location by setting the `LAZYLLM_CONFIG` environment variable to your preferred path.

## Configuration Structure

The configuration file is organized into sections:

```toml
[ollama]
# Ollama-specific settings

[gemini]
# Gemini-specific settings

[ui]
# User interface settings

[security]
# Security and sandboxing settings

[logging]
# Logging configuration
```

## Provider Configuration

### Ollama Provider

```toml
[ollama]
base_url = "http://localhost:11434"  # Ollama server URL
default_model = "llama2"             # Default model to use
timeout = 30                         # Request timeout in seconds
```

### Gemini Provider

```toml
[gemini]
api_key = "your-api-key-here"        # Gemini API key
default_model = "gemini-pro"         # Default model to use
timeout = 30                         # Request timeout in seconds
```

## UI Configuration

```toml
[ui]
theme = "default"                    # UI theme (default, dark, light)
show_thinking_bar = true             # Show thinking indicator
show_timestamps = false              # Show message timestamps
max_history = 100                    # Maximum messages to keep in history
```

## Security Configuration

```toml
[security]
enable_sandbox = true                # Enable file system sandboxing
allowed_paths = [                    # Paths allowed for file operations
    "/home/user/documents",
    "/tmp"
]
blocked_paths = [                    # Paths blocked for file operations
    "/etc",
    "/root"
]
```

## Logging Configuration

```toml
[logging]
level = "info"                       # Log level (trace, debug, info, warn, error)
file = "lazyllm.log"                 # Log file path (empty for stdout only)
max_size = 10                        # Max log file size in MB
backup_count = 5                     # Number of backup files to keep
```

## Environment Variables

LazyLLM also supports environment variables for configuration:

- `LAZYLLM_CONFIG`: Path to configuration file
- `LAZYLLM_OLLAMA_BASE_URL`: Ollama server URL
- `LAZYLLM_GEMINI_API_KEY`: Gemini API key
- `LAZYLLM_UI_THEME`: UI theme
- `LAZYLLM_LOG_LEVEL`: Logging level

Environment variables take precedence over configuration file settings.
